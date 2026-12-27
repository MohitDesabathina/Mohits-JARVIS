import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { Snapshot, Task } from "./api";
import { spoken } from "./speech";

const bridge = vi.hoisted(() => ({ invoke: vi.fn(), listen: vi.fn(), openUrl: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: bridge.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: bridge.listen }));
vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: bridge.openUrl }));

import { App } from "./App";

const task = (over: Partial<Task>): Task => ({
  id: 1,
  prompt: "hello",
  kind: "ask",
  state: "succeeded",
  answer: "hi",
  source: "claude",
  error: null,
  created_at: 0,
  effect: null,
  ...over,
});

let data: Snapshot;
let refuse: string | null;

beforeEach(() => {
  data = {
    phase: "idle",
    route: "automatic",
    owner: "Mohit",
    tasks: [],
    providers: [
      { name: "claude", allowed: true, daily_calls: 50, calls_today: 3, paused_until: null, reason: "" },
      { name: "codex", allowed: false, daily_calls: 50, calls_today: 0, paused_until: null, reason: "" },
    ],
    memories: [],
    reminders: [],
    indicators: { finished: 0, succeeded: 0, without_ai: 0, call_p95_ms: null },
  };
  refuse = null;
  bridge.invoke.mockReset().mockImplementation((command: string) => {
    if (command === "snapshot") return Promise.resolve(data);
    if (command === "submit" && refuse) return Promise.reject(refuse);
    return Promise.resolve(command === "starts_with_computer"
        ? false
        : command === "keeps_awake"
          ? true
          : undefined);
  });
  bridge.listen.mockReset().mockResolvedValue(() => undefined);
  bridge.openUrl.mockReset().mockResolvedValue(undefined);
  vi.stubGlobal("speechSynthesis", { cancel: vi.fn(), getVoices: () => [], speak: vi.fn() });
});
afterEach(cleanup);

test("sends a request with Enter and clears the box", async () => {
  render(<App />);
  const box = await screen.findByLabelText("Ask or tell JARVIS");
  fireEvent.change(box, { target: { value: " open chrome " } });
  fireEvent.keyDown(box, { key: "Enter" });
  expect(bridge.invoke).toHaveBeenCalledWith("submit", { text: "open chrome" });
  expect(box).toHaveProperty("value", "");
});

test("shows a refusal and gives the words back", async () => {
  refuse = "20 requests are unfinished.";
  render(<App />);
  const box = await screen.findByLabelText("Ask or tell JARVIS");
  fireEvent.change(box, { target: { value: "why?" } });
  fireEvent.keyDown(box, { key: "Enter" });
  expect(await screen.findByRole("alert")).toHaveProperty(
    "textContent",
    expect.stringContaining("unfinished"),
  );
  expect(box).toHaveProperty("value", "why?");
});

test("an action waits for a yes, and says what it will do", async () => {
  data.phase = "awaiting_approval";
  data.tasks = [
    task({ id: 7, kind: "action", state: "awaiting_approval", answer: null, effect: "Close every Notepad window" }),
  ];
  render(<App />);
  expect(await screen.findByText("Close every Notepad window?")).toBeTruthy();
  expect(screen.getByRole("status").textContent).toBe("Waiting for your OK");
  fireEvent.click(screen.getByText("Yes, go ahead"));
  expect(bridge.invoke).toHaveBeenCalledWith("approve", { id: 7 });
});

test("an answer can't run script, load an image or open anything but https", async () => {
  data.tasks = [
    task({
      answer:
        "<img src=x onerror=alert(1)> ![pic](https://evil.test/p.png) [bad](javascript:alert(1)) [file](file:///c:/x) [good](https://example.com)",
    }),
  ];
  const { container } = render(<App />);
  const good = await screen.findByText("good");
  expect(container.querySelector("img, script")).toBeNull();
  expect(container.querySelectorAll(".answer a")).toHaveLength(1);
  fireEvent.click(good);
  expect(bridge.openUrl).toHaveBeenCalledWith("https://example.com");
});

test("every panel opens, and stop works", async () => {
  render(<App />);
  for (const name of ["Memory", "Reminders", "Settings", "Providers"]) {
    fireEvent.click(await screen.findByRole("tab", { name }));
    expect(screen.getByRole("tab", { name }).getAttribute("aria-selected")).toBe("true");
  }
  fireEvent.click(screen.getByText("Stop everything"));
  await waitFor(() => expect(bridge.invoke).toHaveBeenCalledWith("stop_all"));
});

test("speech leaves out code, links and symbols", () => {
  expect(spoken("**Use** [Java](https://java.com) `now`\n```js\nx()\n```")).toBe("Use Java now (code)");
});

test("reads every new answer once, even out of order and with a late voice", async () => {
  localStorage.setItem("aloud", "yes");
  const said: string[] = [];
  let voices: { lang: string; localService: boolean }[] = [];
  let loaded = () => {};
  vi.stubGlobal("SpeechSynthesisUtterance", class { constructor(public text: string) {} });
  vi.stubGlobal("speechSynthesis", {
    cancel: vi.fn(),
    getVoices: () => voices,
    addEventListener: (_: string, handler: () => void) => (loaded = handler),
    speak: (speech: { text: string }) => said.push(speech.text),
  });
  const pending = task({ id: 5, state: "running", answer: null });
  data.tasks = [task({ id: 4, answer: "old" }), pending];
  render(<App />);
  await screen.findByText("old");
  const changed = bridge.listen.mock.calls[0]?.[1] as () => void;
  const show = async (tasks: Task[]) => {
    data = { ...data, tasks };
    await act(async () => changed());
  };
  await show([task({ id: 4, answer: "old" }), pending, task({ id: 6, answer: "six" })]);
  voices = [{ lang: "en-US", localService: true }];
  await act(async () => loaded());
  await show([task({ id: 4, answer: "old" }), task({ id: 5, answer: "five" }), task({ id: 6, answer: "six" })]);
  expect(said).toEqual(["six", "five"]);
  localStorage.clear();
});

test("says why it could not start", async () => {
  bridge.invoke.mockRejectedValue("This data was saved by a newer JARVIS.");
  render(<App />);
  expect(await screen.findByText(/newer JARVIS/)).toBeTruthy();
});

test("does not claim to control account spending", async () => {
  render(<App />);
  expect((await screen.findAllByText(/turned on paid extra usage/)).length).toBe(2);
});

test("the keep-awake switch shows its state and can be turned off", async () => {
  render(<App />);
  fireEvent.click(await screen.findByRole("tab", { name: "Settings" }));
  const box = await screen.findByLabelText("Keep my PC awake while JARVIS runs");
  await waitFor(() => expect(box).toHaveProperty("checked", true));
  fireEvent.click(box);
  expect(bridge.invoke).toHaveBeenCalledWith("set_keeps_awake", { enabled: false });
  await waitFor(() => expect(box).toHaveProperty("checked", false));
});
