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
  error: null,
  created_at: 0,
  effect: null,
  ...over,
});

let data: Snapshot;
let refuse: string | null;
let downloadMb: number;
let mindMb: number;
let online: string;
let hear: (submitted: boolean) => void;

beforeEach(() => {
  data = {
    phase: "idle",
    owner: "Mohit",
    tasks: [],
    memories: [],
    reminders: [],
    indicators: { finished: 0, succeeded: 0 },
  };
  refuse = null;
  downloadMb = 0;
  mindMb = 0;
  online = "off";
  localStorage.clear();
  bridge.invoke.mockReset().mockImplementation((command: string) => {
    if (command === "snapshot") return Promise.resolve(data);
    if (command === "submit" && refuse) return Promise.reject(refuse);
    if (command === "online") return Promise.resolve(online);
    if (command === "mind") return Promise.resolve(mindMb);
    if (command === "speech")
      return Promise.resolve({ language: "automatic", download_mb: downloadMb });
    if (command === "listen") return new Promise((resolve) => (hear = resolve));
    return Promise.resolve({ starts_with_computer: false, keeps_awake: true }[command]);
  });
  bridge.listen.mockReset().mockResolvedValue(() => undefined);
  bridge.openUrl.mockReset().mockResolvedValue(undefined);
  vi.stubGlobal("speechSynthesis", { cancel: vi.fn(), getVoices: () => [], speak: vi.fn() });
});
afterEach(cleanup);

/** The newest handler for an event from the Rust side. */
const on = (name: string) =>
  bridge.listen.mock.calls.findLast((call) => call[0] === name)?.[1] as (event?: unknown) => void;

const press = async (name: string) => {
  const button = await screen.findByRole("button", { name });
  await act(async () => fireEvent.click(button));
};

/** Voices that say nothing and record what they were given. */
const recordSpeech = () => {
  const said: string[] = [];
  vi.stubGlobal("SpeechSynthesisUtterance", class { constructor(public text: string) {} });
  vi.stubGlobal("speechSynthesis", {
    cancel: vi.fn(),
    getVoices: () => [{ lang: "en-US", localService: true }],
    speak: (speech: { text: string }) => said.push(speech.text),
  });
  return said;
};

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
  for (const name of ["Memory", "Settings", "Reminders"]) {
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
  const changed = on("changed");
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

test("the keep-awake switch shows its state and can be turned off", async () => {
  render(<App />);
  fireEvent.click(await screen.findByRole("tab", { name: "Settings" }));
  const box = await screen.findByLabelText("Keep my PC awake while JARVIS runs");
  await waitFor(() => expect(box).toHaveProperty("checked", true));
  fireEvent.click(box);
  expect(bridge.invoke).toHaveBeenCalledWith("set_keeps_awake", { enabled: false });
  await waitFor(() => expect(box).toHaveProperty("checked", false));
});

test("a spoken request is submitted, and its question and failure are spoken", async () => {
  const said = recordSpeech();
  render(<App />);
  await press("Talk");
  expect(screen.getByRole("status").textContent).toBe("Listening");
  await act(async () => on("hearing")({ payload: null }));
  expect(screen.getByRole("status").textContent).toBe("Working out what you said");
  await act(async () => hear(true));
  const show = async (tasks: Task[]) => {
    data = { ...data, tasks };
    await act(async () => on("changed")());
  };
  await show([task({ state: "awaiting_approval", answer: null, effect: "Close every Notepad window" })]);
  await show([task({ state: "failed", answer: null, error: "Notepad isn't open." })]);
  expect(said).toEqual(["Close every Notepad window?", "Notepad isn't open."]);
});

test("a second press ends the recording, and stop leaves no complaint", async () => {
  render(<App />);
  await press("Talk");
  fireEvent.click(screen.getByRole("button", { name: "Done" }));
  expect(bridge.invoke).toHaveBeenCalledWith("finish_listening");
  fireEvent.click(screen.getByText("Stop everything"));
  await act(async () => hear(false));
  expect(screen.queryByRole("alert")).toBeNull();
  expect(screen.getByRole("status").textContent).toBe("Ready");
  await act(async () => void on("talk")());
  await act(async () => hear(false));
  expect(screen.getByRole("alert").textContent).toContain("didn't hear anything");
});

test("asks before downloading, and the microphone stays off until then", async () => {
  downloadMb = 531;
  render(<App />);
  await press("Talk");
  expect(screen.getByText(/531 MB/)).toBeTruthy();
  expect(bridge.invoke).not.toHaveBeenCalledWith("listen");
  downloadMb = 0;
  await press("Download");
  expect(bridge.invoke).toHaveBeenCalledWith("install_speech");
  expect(screen.queryByText(/531 MB/)).toBeNull();
});

test("a question that arrives while listening is spoken afterwards", async () => {
  const said = recordSpeech();
  render(<App />);
  await press("Talk");
  data = {
    ...data,
    tasks: [task({ state: "awaiting_approval", answer: null, effect: "Close every Notepad window" })],
  };
  await act(async () => on("changed")());
  expect(said).toEqual([]);
  await act(async () => hear(true));
  expect(said).toEqual(["Close every Notepad window?"]);
});

test("the stop shortcut silences JARVIS and leaves no complaint", async () => {
  render(<App />);
  await press("Talk");
  const before = vi.mocked(speechSynthesis.cancel).mock.calls.length;
  await act(async () => on("stopped")());
  await act(async () => hear(false));
  expect(vi.mocked(speechSynthesis.cancel).mock.calls.length).toBeGreaterThan(before);
  expect(screen.queryByRole("alert")).toBeNull();
});

test("a download can be stopped", async () => {
  downloadMb = 500;
  render(<App />);
  await press("Talk");
  const answer = bridge.invoke.getMockImplementation();
  bridge.invoke.mockImplementation((command: string) =>
    command === "install_speech" ? new Promise(() => undefined) : answer?.(command),
  );
  await press("Download");
  await press("Stop");
  expect(bridge.invoke).toHaveBeenCalledWith("stop_download");
});

test("only closing warns about unsaved work", async () => {
  data.tasks = [
    task({ kind: "action", state: "awaiting_approval", answer: null, effect: "Remind you today at 6:00 PM: call" }),
  ];
  render(<App />);
  expect(await screen.findByText("Remind you today at 6:00 PM: call?")).toBeTruthy();
  expect(screen.queryByText(/Unsaved work/)).toBeNull();
});

test("the AI is offered once, and stays available in Settings", async () => {
  mindMb = 2620;
  render(<App />);
  expect(await screen.findByText(/runs only on\s+this PC. It is a one-time/)).toBeTruthy();
  await press("Not now");
  expect(screen.queryByText(/one-time download/)).toBeNull();
  fireEvent.click(screen.getByRole("tab", { name: "Settings" }));
  await press("Download the AI (2.6 GB)");
  expect(bridge.invoke).toHaveBeenCalledWith("install_mind");
});

test("the NVIDIA key is saved, never shown again, and can be removed", async () => {
  render(<App />);
  fireEvent.click(await screen.findByRole("tab", { name: "Settings" }));
  const field = await screen.findByLabelText("NVIDIA key");
  expect(field).toHaveProperty("type", "password");
  fireEvent.change(field, { target: { value: "nvapi-made-up" } });
  online = "on";
  await press("Save key");
  expect(bridge.invoke).toHaveBeenCalledWith("set_online_key", { key: "nvapi-made-up" });
  expect(field).toHaveProperty("value", "");
  expect(await screen.findByText(/takes over by itself/)).toBeTruthy();
  online = "refused";
  data = { ...data };
  await act(async () => on("changed")());
  expect(await screen.findByText(/doesn't accept this key/)).toBeTruthy();
  online = "off";
  await press("Remove key");
  expect(bridge.invoke).toHaveBeenCalledWith("set_online_key", { key: "" });
  expect(await screen.findByText(/Without a key/)).toBeTruthy();
});

test("shows when it is working out what was meant", async () => {
  data.phase = "thinking";
  render(<App />);
  expect((await screen.findByRole("status")).textContent).toBe("Working out what you mean");
});
