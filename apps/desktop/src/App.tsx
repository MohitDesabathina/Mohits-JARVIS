import { type FormEvent, type KeyboardEvent, useCallback, useEffect, useRef, useState } from "react";
import { api, type Language, type Snapshot, type Speech, type Task } from "./api";
import { Conversation } from "./Conversation";
import { Orb, type OrbState } from "./Orb";
import { Memory, Reminders, Settings } from "./Panels";
import { hush, speak } from "./speech";

const TABS = ["Reminders", "Memory", "Settings"] as const;
type Tab = (typeof TABS)[number];

function toSay(task: Task): string | null {
  switch (task.state) {
    case "succeeded":
      return task.answer;
    case "failed":
      return task.error;
    case "awaiting_approval":
      return task.effect && `${task.effect}?`;
    default:
      return null;
  }
}

export function App() {
  const [data, setData] = useState<Snapshot | null>(null);
  const [problem, setProblem] = useState("");
  const [text, setText] = useState("");
  const [tab, setTab] = useState<Tab>("Reminders");
  const [speaking, setSpeaking] = useState(false);
  const [aloud, setAloud] = useState(() => localStorage.getItem("aloud") === "yes");
  const [speech, setSpeech] = useState<Speech | null>(null);
  const [offer, setOffer] = useState(false);
  const [download, setDownload] = useState<{ what: "speech" | "mind"; percent: number } | null>(null);
  const [mindMb, setMindMb] = useState(0);
  const [later, setLater] = useState(() => localStorage.getItem("mind-later") === "yes");
  const [mic, setMic] = useState<"off" | "listening" | "transcribing">("off");
  const [level, setLevel] = useState(0);
  const micOn = useRef(false);
  const stopped = useRef(false);
  /** Whether the last request was spoken, so its answer should be too. */
  const spoke = useRef(false);
  const loads = useRef(0);
  const heard = useRef<Set<string> | null>(null);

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

  // Says each new answer, failure and question once, in the order they arrive, and
  // never the ones from before this launch.
  useEffect(() => {
    // The microphone would hear JARVIS too, so this runs again once it is off.
    if (!data || mic === "listening") return;
    const news = data.tasks.flatMap((task) => {
      const words = toSay(task);
      return words ? [{ key: `${task.id} ${task.state}`, words }] : [];
    });
    const before = heard.current;
    heard.current = new Set(news.map(({ key }) => key));
    if (!before || !(aloud || spoke.current)) return;
    for (const { words } of news.filter(({ key }) => !before.has(key))) {
      speak(words, setSpeaking).then((said) => {
        if (!said) setProblem("This computer has no installed voice to read answers with.");
      });
    }
  }, [data, aloud, mic]);

  const loadSpeech = useCallback(
    () => api.speech().then(setSpeech, (error: unknown) => setProblem(String(error))),
    [],
  );

  const loadMind = useCallback(
    () => api.mind().then(setMindMb, (error: unknown) => setProblem(String(error))),
    [],
  );

  const talk = useCallback(async () => {
    if (micOn.current) {
      act(api.finishListening()); // A second press means "that's all".
      return;
    }
    micOn.current = true;
    stopped.current = false;
    hush(); // JARVIS stops talking when you start.
    setProblem("");
    setLevel(0);
    try {
      const current = await api.speech();
      setSpeech(current);
      if (current.download_mb > 0) {
        setOffer(true);
        return;
      }
      if (stopped.current) return;
      hush(); // Again, for anything said since.
      setMic("listening");
      spoke.current = true;
      const heard = await api.listen();
      if (!heard && !stopped.current) setProblem("I didn't hear anything.");
    } catch (error) {
      setProblem(String(error));
    } finally {
      micOn.current = false;
      setMic("off");
      load();
    }
  }, [act, load]);

  useEffect(() => {
    loadSpeech();
    loadMind();
  }, [loadSpeech, loadMind]);

  useEffect(() => {
    const events = [
      api.onTalk(talk),
      api.onStopped(() => {
        hush();
        stopped.current = true;
      }),
      api.onHearing((heard) => {
        if (!micOn.current) return;
        if (heard === null) setMic("transcribing");
        else setLevel(heard);
      }),
      api.onDownload((percent) => setDownload((now) => now && { ...now, percent })),
    ];
    for (const event of events) event.catch((error: unknown) => setProblem(String(error)));
    return () => {
      for (const event of events) event.then((stop) => stop()).catch(() => undefined);
    };
  }, [talk]);

  const install = (what: "speech" | "mind") => {
    setDownload({ what, percent: 0 });
    const [work, reload] =
      what === "speech"
        ? [api.installSpeech().then(() => setOffer(false)), loadSpeech]
        : [api.installMind(), loadMind];
    act(
      work.finally(() => {
        setDownload(null);
        reload();
      }),
    );
  };

  const setLanguage = (language: Language) =>
    act(api.setSpeechLanguage(language).finally(loadSpeech));

  const send = (event?: FormEvent) => {
    event?.preventDefault();
    const request = text.trim();
    if (!request) return;
    spoke.current = false;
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
    hush(); // At once. The reply to this also silences and marks it, as the shortcut does.
    stopped.current = true;
    act(api.stopAll());
  };

  if (!data) return <main className="loading">{problem || "Starting…"}</main>;

  const phase: OrbState =
    mic !== "off"
      ? mic
      : data.phase !== "idle"
        ? data.phase
        : problem
          ? "error"
          : speaking
            ? "speaking"
            : "idle";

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
          {tab === "Memory" && <Memory data={data} act={act} />}
          {tab === "Reminders" && <Reminders data={data} act={act} />}
          {tab === "Settings" && (
            <Settings
              data={data}
              act={act}
              aloud={aloud}
              language={speech?.language ?? "automatic"}
              setLanguage={setLanguage}
              mindMb={download ? 0 : mindMb}
              installMind={() => install("mind")}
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
        {download ? (
          <div className="notice">
            <label>
              Downloading {download.what === "speech" ? "speech understanding" : "the AI"}:{" "}
              {download.percent}%
              <progress max={100} value={download.percent} />
            </label>
            <button onClick={() => act(api.stopDownload())}>Stop</button>
          </div>
        ) : offer && speech && speech.download_mb > 0 ? (
          <div className="notice">
            <p>
              To understand speech on this PC, JARVIS needs a free, one-time download of{" "}
              {speech.download_mb} MB. Your voice then never leaves the PC.
            </p>
            <button className="primary" onClick={() => install("speech")}>
              Download
            </button>
            <button onClick={() => setOffer(false)}>Not now</button>
          </div>
        ) : (
          mindMb > 0 &&
          !later && (
            <div className="notice">
              <p>
                To understand you in your own words, JARVIS can use a free AI that runs only on
                this PC. It is a one-time download of {(mindMb / 1000).toFixed(1)} GB, and uses up
                to 4 GB of memory while it works.
              </p>
              <button className="primary" onClick={() => install("mind")}>
                Download
              </button>
              <button
                onClick={() => {
                  localStorage.setItem("mind-later", "yes");
                  setLater(true);
                }}
              >
                Not now
              </button>
            </div>
          )
        )}
        {problem && (
          <p className="problem" role="alert">
            {problem} <button onClick={() => setProblem("")}>Dismiss</button>
          </p>
        )}
        <form onSubmit={send}>
          <textarea
            aria-label="Ask or tell JARVIS"
            placeholder="Press Talk, or type here…"
            rows={2}
            value={text}
            onChange={(event) => setText(event.target.value)}
            onKeyDown={onKey}
            autoFocus
          />
          <button
            type="button"
            className={mic === "listening" ? "mic on" : "mic primary"}
            aria-pressed={mic === "listening"}
            disabled={mic === "transcribing"}
            onClick={talk}
            title="Ctrl+Alt+Space"
          >
            {mic === "listening" ? "Done" : "Talk"}
            <meter max={1} value={mic === "listening" ? level : 0} aria-hidden="true" />
          </button>
          <button disabled={!text.trim()}>
            Send
          </button>
        </form>
      </main>
    </div>
  );
}
