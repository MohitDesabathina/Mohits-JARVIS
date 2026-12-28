import { useEffect, useState } from "react";
import { api, type Language, type Online, type Snapshot } from "./api";

interface Props {
  data: Snapshot;
  act: (work: Promise<unknown>) => void;
}

const when = (ms: number) =>
  new Date(ms).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" });

export function Memory({ data, act }: Props) {
  return (
    <section>
      <h2>Memory</h2>
      <p className="quiet">
        Saved on this computer, and never sent anywhere.
      </p>
      {data.memories.length === 0 && <p>Nothing yet. Say "remember that…"</p>}
      <ul className="rows">
        {data.memories.map((memory) => (
          <li key={memory.id}>
            <span>{memory.text}</span>
            <button aria-label={`Forget ${memory.text}`} onClick={() => act(api.forget(memory.id))}>
              Forget
            </button>
          </li>
        ))}
      </ul>
    </section>
  );
}

export function Reminders({ data, act }: Props) {
  return (
    <section>
      <h2>Reminders</h2>
      {data.reminders.length === 0 && <p>None set. Say "remind me to…"</p>}
      <ul className="rows">
        {data.reminders.map((reminder) => (
          <li key={reminder.id}>
            <span>
              {reminder.text}
              <small>
                {reminder.fired_at ? "Was due " : ""}
                {when(reminder.due_at)}
              </small>
            </span>
            <button
              aria-label={`Remove ${reminder.text}`}
              onClick={() => act(api.deleteReminder(reminder.id))}
            >
              {reminder.fired_at ? "Done" : "Remove"}
            </button>
          </li>
        ))}
      </ul>
    </section>
  );
}

const LANGUAGES: [Language, string][] = [
  ["automatic", "Any of the three"],
  ["english", "English"],
  ["hindi", "हिन्दी (Hindi)"],
  ["telugu", "తెలుగు (Telugu)"],
];

const ONLINE = {
  off: "Without a key, only the AI on this PC is used.",
  on: "On. If NVIDIA doesn't answer, the AI on this PC takes over by itself.",
  resting: "NVIDIA didn't answer just now, so the AI on this PC is doing the work.",
  refused: "NVIDIA doesn't accept this key. The AI on this PC is doing the work.",
};

/** The one place for the NVIDIA key. It is never shown again after it is saved. */
function OnlineAi({ data, act }: Pick<Props, "data" | "act">) {
  const [state, setState] = useState<Online>("off");
  const [key, setKey] = useState("");
  // Again after every request, which may have found it down.
  useEffect(() => act(api.online().then(setState)), [act, data]);
  const save = (value: string) => {
    setKey("");
    act(api.setOnlineKey(value).then(api.online).then(setState));
  };
  return (
    <>
      <form
        className="field"
        onSubmit={(event) => {
          event.preventDefault();
          if (key.trim()) save(key);
        }}
      >
        <label>
          NVIDIA key{" "}
          <input
            type="password"
            autoComplete="off"
            placeholder={state === "off" ? "nvapi-…" : "Saved"}
            value={key}
            onChange={(event) => setKey(event.target.value)}
          />
        </label>{" "}
        <button type="submit" disabled={!key.trim()}>
          Save key
        </button>{" "}
        {state !== "off" && (
          <button type="button" onClick={() => save("")}>
            Remove key
          </button>
        )}
      </form>
      <p className="quiet">
        {ONLINE[state]} NVIDIA gets only the words of a request that JARVIS can't work out by
        itself, never your screen, files or voice. Its free access is meant for testing and not for
        personal information, so requests with passwords, reminders or things to remember stay on
        this PC.
      </p>
    </>
  );
}

export function Settings({
  data,
  act,
  aloud,
  setAloud,
  language,
  setLanguage,
  mindMb,
  installMind,
}: Props & {
  aloud: boolean;
  setAloud: (on: boolean) => void;
  language: Language;
  setLanguage: (language: Language) => void;
  mindMb: number;
  installMind: () => void;
}) {
  const [startup, setStartup] = useState(false);
  const [awake, setAwake] = useState(false);
  const [confirming, setConfirming] = useState(false);
  useEffect(() => act(api.startsWithComputer().then(setStartup)), [act]);
  useEffect(() => act(api.keepsAwake().then(setAwake)), [act]);
  const { finished, succeeded } = data.indicators;
  return (
    <section>
      <h2>Settings</h2>
      <label className="field">
        Your name
        <input
          key={data.owner}
          defaultValue={data.owner}
          maxLength={60}
          onBlur={(event) => {
            if (event.target.value !== data.owner) act(api.setOwner(event.target.value));
          }}
        />
      </label>
      <label className="field">
        I speak
        <select value={language} onChange={(e) => setLanguage(e.target.value as Language)}>
          {LANGUAGES.map(([value, label]) => (
            <option key={value} value={value}>
              {label}
            </option>
          ))}
        </select>
      </label>
      <p className="quiet">
        Speech is understood on this computer and never recorded. Choosing one language makes
        JARVIS hear it more reliably.
      </p>
      {mindMb > 0 && (
        <p>
          <button onClick={installMind}>Download the AI ({(mindMb / 1000).toFixed(1)} GB)</button>{" "}
          It runs only on this PC and lets JARVIS understand freer wording.
        </p>
      )}
      <OnlineAi data={data} act={act} />
      <label className="switch">
        <input type="checkbox" checked={aloud} onChange={(e) => setAloud(e.target.checked)} />
        Read every answer aloud, not only when I speak
      </label>
      <label className="switch">
        <input
          type="checkbox"
          checked={startup}
          onChange={(event) => {
            const enabled = event.target.checked;
            act(api.setStartsWithComputer(enabled).then(() => setStartup(enabled)));
          }}
        />
        Start with this computer
      </label>
      <label className="switch">
        <input
          type="checkbox"
          checked={awake}
          onChange={(event) => {
            const enabled = event.target.checked;
            act(api.setKeepsAwake(enabled).then(() => setAwake(enabled)));
          }}
        />
        Keep my PC awake while JARVIS runs
      </label>
      <p className="quiet">
        The screen can still turn off, and you can still choose Sleep yourself. A laptop on battery
        may sleep anyway. A reminder that comes
        due during sleep appears when the PC wakes.
      </p>
      <p className="quiet">
        Closing the window keeps JARVIS in the tray, so reminders still work. Quit from the tray
        icon. Anywhere on this PC, press <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>Space</kbd> to talk and{" "}
        <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>Backspace</kbd> to stop everything.
      </p>
      <h3>Last 7 days</h3>
      <dl>
        <dt>Requests finished</dt>
        <dd>{finished}</dd>
        <dt>Succeeded</dt>
        <dd>{finished ? `${Math.round((succeeded / finished) * 100)}%` : "No data yet"}</dd>
      </dl>
      <h3>History</h3>
      {confirming ? (
        <p>
          Erase every finished request and answer? This can't be undone.{" "}
          <button
            className="danger"
            onClick={() => {
              setConfirming(false);
              act(api.clearHistory());
            }}
          >
            Erase
          </button>{" "}
          <button onClick={() => setConfirming(false)}>Keep</button>
        </p>
      ) : (
        <button onClick={() => setConfirming(true)}>Erase history…</button>
      )}
    </section>
  );
}
