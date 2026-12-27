import { type FormEvent, type KeyboardEvent, useCallback, useEffect, useRef, useState } from "react";
import { api, type Snapshot } from "./api";
import { Conversation } from "./Conversation";
import { Orb, type OrbState } from "./Orb";
import { Memory, Providers, Reminders, Settings } from "./Panels";
import { hush, speak } from "./speech";

const TABS = ["Providers", "Memory", "Reminders", "Settings"] as const;
type Tab = (typeof TABS)[number];

export function App() {
  const [data, setData] = useState<Snapshot | null>(null);
  const [problem, setProblem] = useState("");
  const [text, setText] = useState("");
  const [tab, setTab] = useState<Tab>("Providers");
  const [speaking, setSpeaking] = useState(false);
  const [aloud, setAloud] = useState(() => localStorage.getItem("aloud") === "yes");
  const loads = useRef(0);
  const heard = useRef<Set<number> | null>(null);

  const load = useCallback(async () => {
    const turn = ++loads.current;
    try {
      const next = await api.snapshot();
      if (turn === loads.current) setData(next); // An older reply must not replace a newer one.
    } catch (error) {
      setProblem(String(error));
    }
  }, []);

  /** Runs a command, shows its failure, and refreshes what is on screen. */
  const act = useCallback(
    (work: Promise<unknown>) => {
      setProblem("");
      work.catch((error: unknown) => setProblem(String(error))).finally(load);
    },
    [load],
  );

  useEffect(() => {
    const listening = api.onChanged(load);
    load();
    listening.catch((error: unknown) => setProblem(String(error)));
    return () => {
      listening.then((stop) => stop()).catch(() => undefined); // Reported above.
    };
  }, [load]);

  // Reads each new answer once, in the order they arrive, and never the ones
  // from before this launch.
  useEffect(() => {
    if (!data) return;
    const answered = data.tasks.filter((task) => task.state === "succeeded");
    const before = heard.current;
    heard.current = new Set(answered.map((task) => task.id));
    if (!before || !aloud) return;
    for (const task of answered.filter(({ id }) => !before.has(id))) {
      speak(task.answer ?? "", setSpeaking).then((spoke) => {
        if (!spoke) setProblem("This computer has no installed voice to read answers with.");
      });
    }
  }, [data, aloud]);

  const send = (event?: FormEvent) => {
    event?.preventDefault();
    const request = text.trim();
    if (!request) return;
    hush();
    setText("");
    act(
      api.submit(request).catch((error: unknown) => {
        setText((current) => current || request); // Give the words back to fix and resend.
        throw error;
      }),
    );
  };

  const onKey = (event: KeyboardEvent) => {
    if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing) {
      event.preventDefault();
      send();
    }
  };

  const stopEverything = () => {
    hush();
    act(api.stopAll());
  };

  if (!data) return <main className="loading">{problem || "Starting…"}</main>;

  const phase: OrbState =
    data.phase === "idle" ? (problem ? "error" : speaking ? "speaking" : "idle") : data.phase;
  const needsProvider = data.route !== "local" && !data.providers.some((p) => p.allowed);

  return (
    <div className="layout">
      <aside>
        <Orb state={phase} />
        <button className="stop" onClick={stopEverything}>
          Stop everything
        </button>
        <div role="tablist" aria-label="Panels" className="tabs">
          {TABS.map((name) => (
            <button
              key={name}
              role="tab"
              id={`tab-${name}`}
              aria-selected={tab === name}
              aria-controls="panel"
              onClick={() => setTab(name)}
            >
              {name}
            </button>
          ))}
        </div>
        <div role="tabpanel" id="panel" aria-labelledby={`tab-${tab}`} className="panel">
          {tab === "Providers" && <Providers data={data} act={act} />}
          {tab === "Memory" && <Memory data={data} act={act} />}
          {tab === "Reminders" && <Reminders data={data} act={act} />}
          {tab === "Settings" && (
            <Settings
              data={data}
              act={act}
              aloud={aloud}
              setAloud={(on) => {
                localStorage.setItem("aloud", on ? "yes" : "no");
                if (!on) hush();
                setAloud(on);
              }}
            />
          )}
        </div>
      </aside>
      <main>
        <h1>Mohit's JARVIS</h1>
        <div className="scroll">
          <Conversation tasks={data.tasks} act={act} />
        </div>
        {needsProvider && (
          <p className="notice">
            Questions need an AI. Turn on Claude or ChatGPT under{" "}
            <button onClick={() => setTab("Providers")}>Providers</button>
          </p>
        )}
        {problem && (
          <p className="problem" role="alert">
            {problem} <button onClick={() => setProblem("")}>Dismiss</button>
          </p>
        )}
        <form onSubmit={send}>
          <textarea
            aria-label="Ask or tell JARVIS"
            placeholder="Ask or tell JARVIS…"
            rows={2}
            value={text}
            onChange={(event) => setText(event.target.value)}
            onKeyDown={onKey}
            autoFocus
          />
          <button className="primary" disabled={!text.trim()}>
            Send
          </button>
        </form>
      </main>
    </div>
  );
}
