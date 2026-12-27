import { useEffect, useState } from "react";
import { api, type Provider, type Route, type SignIn, type Snapshot } from "./api";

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
        Saved on this computer. When a question matches one, that memory is sent along with it.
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

const PROVIDER: Record<Provider["name"], { title: string; company: string }> = {
  claude: { title: "Claude", company: "Anthropic" },
  codex: { title: "ChatGPT, through Codex", company: "OpenAI" },
};

function ProviderCard({
  provider,
  signIn,
  act,
}: {
  provider: Provider;
  signIn: SignIn | undefined;
  act: Props["act"];
}) {
  const { title, company } = PROVIDER[provider.name];
  const save = (allowed: boolean, calls = provider.daily_calls) =>
    act(api.setProvider(provider.name, allowed, calls));
  return (
    <article className="card">
      <label className="switch">
        <input
          type="checkbox"
          checked={provider.allowed}
          onChange={(event) => save(event.target.checked)}
        />
        <strong>{title}</strong>
      </label>
      <p className="quiet">
        When on, your questions go to {company}, with recent messages and any memories that match.
        Research sends only the question.
      </p>
      <dl>
        <dt>Sign-in</dt>
        <dd>
          {signIn ? (signIn.problem ?? "Ready, using your subscription") : "Not checked yet"}
        </dd>
        <dt>Calls in 24 hours</dt>
        <dd>
          {provider.calls_today} of{" "}
          <input
            type="number"
            min={1}
            max={1000}
            aria-label={`Daily call limit for ${title}`}
            key={provider.daily_calls}
            defaultValue={provider.daily_calls}
            onBlur={(event) => {
              const calls = event.target.valueAsNumber;
              if (Number.isInteger(calls) && calls !== provider.daily_calls) {
                save(provider.allowed, calls);
              }
            }}
          />
        </dd>
        <dt>Allowance left</dt>
        <dd>Unknown. The tool doesn't report it.</dd>
        <dt>Extra API spending</dt>
        <dd>
          None through JARVIS: it never uses an API key. If you turned on paid extra usage in your{" "}
          {company} account, turn it off there, because JARVIS can't see it.
        </dd>
        {provider.paused_until && (
          <>
            <dt>Paused</dt>
            <dd>
              Until {when(provider.paused_until)}, {provider.reason}{" "}
              <button onClick={() => save(true)}>Resume now</button>
            </dd>
          </>
        )}
      </dl>
    </article>
  );
}

const ROUTES: [Route, string][] = [
  ["automatic", "Automatic: Claude first, then ChatGPT"],
  ["claude", "Only Claude"],
  ["chatgpt", "Only ChatGPT"],
  ["local", "Only this computer"],
];

export function Providers({ data, act }: Props) {
  const [signIns, setSignIns] = useState<SignIn[]>([]);
  const [checking, setChecking] = useState(false);
  const check = () => {
    setChecking(true);
    act(
      api
        .checkSignIns()
        .then(setSignIns)
        .finally(() => setChecking(false)),
    );
  };
  return (
    <section>
      <h2>AI providers</h2>
      <label className="field">
        Who answers questions
        <select
          value={data.route}
          onChange={(event) => act(api.setRoute(event.target.value as Route))}
        >
          {ROUTES.map(([route, label]) => (
            <option key={route} value={route}>
              {label}
            </option>
          ))}
        </select>
      </label>
      {data.providers.map((provider) => (
        <ProviderCard
          key={provider.name}
          provider={provider}
          signIn={signIns.find((signIn) => signIn.name === provider.name)}
          act={act}
        />
      ))}
      <button onClick={check} disabled={checking}>
        {checking ? "Checking…" : "Check sign-ins"}
      </button>
    </section>
  );
}

export function Settings({
  data,
  act,
  aloud,
  setAloud,
}: Props & { aloud: boolean; setAloud: (on: boolean) => void }) {
  const [startup, setStartup] = useState(false);
  const [awake, setAwake] = useState(false);
  const [confirming, setConfirming] = useState(false);
  useEffect(() => act(api.startsWithComputer().then(setStartup)), [act]);
  useEffect(() => act(api.keepsAwake().then(setAwake)), [act]);
  const { finished, succeeded, without_ai, call_p95_ms } = data.indicators;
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
      <label className="switch">
        <input type="checkbox" checked={aloud} onChange={(e) => setAloud(e.target.checked)} />
        Read answers aloud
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
        The screen can still turn off, and you can still choose Sleep yourself. A reminder that comes
        due during sleep appears when the PC wakes.
      </p>
      <p className="quiet">
        Closing the window keeps JARVIS in the tray, so reminders still work. Quit from the tray
        icon. Press <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>Backspace</kbd> anywhere to stop everything.
      </p>
      <h3>Last 7 days</h3>
      <dl>
        <dt>Requests finished</dt>
        <dd>{finished}</dd>
        <dt>Succeeded</dt>
        <dd>{finished ? `${Math.round((succeeded / finished) * 100)}%` : "No data yet"}</dd>
        <dt>Handled without AI</dt>
        <dd>{finished ? `${Math.round((without_ai / finished) * 100)}%` : "No data yet"}</dd>
        <dt>Slowest 5% of AI answers</dt>
        <dd>{call_p95_ms === null ? "No data yet" : `Over ${(call_p95_ms / 1000).toFixed(1)} s`}</dd>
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
