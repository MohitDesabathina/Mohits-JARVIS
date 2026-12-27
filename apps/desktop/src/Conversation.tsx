import { openUrl } from "@tauri-apps/plugin-opener";
import { useEffect, useRef } from "react";
import Markdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { api, type Task } from "./api";

type Act = (work: Promise<unknown>) => void;

const SOURCE: Record<string, string> = { claude: "Claude", codex: "ChatGPT, through Codex" };

/** Links open in the browser. Images are dropped: loading one would tell its server you read it. */
function Answer({ text, act }: { text: string; act: Act }) {
  return (
    <Markdown
      remarkPlugins={[remarkGfm]}
      components={{
        a: ({ href, children }) =>
          href?.startsWith("https://") ? (
            <a
              href={href}
              title={href}
              onClick={(event) => {
                event.preventDefault();
                act(openUrl(href));
              }}
            >
              {children}
            </a>
          ) : (
            <span>{children}</span>
          ),
        img: ({ alt }) => <span>{alt}</span>,
      }}
    >
      {text}
    </Markdown>
  );
}

function Status({ task, act }: { task: Task; act: Act }) {
  switch (task.state) {
    case "queued":
    case "running":
      return (
        <p className="quiet">
          {task.state === "queued" ? "Waiting its turn" : (task.effect ?? "Working on it")}
          {task.kind !== "action" && (
            <button onClick={() => act(api.stop(task.id))}>Cancel</button>
          )}
        </p>
      );
    case "awaiting_approval":
      return (
        <div className="approval" role="alert">
          <p>
            <strong>{task.effect}?</strong> Unsaved work in it could be lost.
          </p>
          <button className="primary" onClick={() => act(api.approve(task.id))}>
            Yes, go ahead
          </button>
          <button onClick={() => act(api.stop(task.id))}>No</button>
        </div>
      );
    case "waiting":
      return (
        <div className="notice">
          <p>I couldn't finish this yet.</p>
          <pre>{task.error}</pre>
          <button onClick={() => act(api.resume(task.id))}>Try again</button>
          <button onClick={() => act(api.stop(task.id))}>Cancel</button>
        </div>
      );
    case "failed":
      return <p className="problem">{task.error}</p>;
    case "cancelled":
      return <p className="quiet">{task.error ?? "Stopped."}</p>;
    case "succeeded":
      return (
        <>
          <Answer text={task.answer ?? ""} act={act} />
          {task.source && task.source !== "JARVIS" && (
            <p className="source">{SOURCE[task.source] ?? task.source}</p>
          )}
        </>
      );
  }
}

export function Conversation({ tasks, act }: { tasks: Task[]; act: Act }) {
  const end = useRef<HTMLDivElement>(null);
  const newest = tasks.at(-1);
  useEffect(() => {
    end.current?.scrollIntoView?.({ block: "end" });
  }, [newest?.id, newest?.state]);

  if (tasks.length === 0) {
    return (
      <div className="empty">
        <p>Try one of these:</p>
        <ul>
          <li>Open Chrome</li>
          <li>Remind me to stretch in 20 minutes</li>
          <li>Remember that I prefer Java</li>
          <li>Research the latest Java release</li>
        </ul>
      </div>
    );
  }
  return (
    <ol className="conversation" aria-label="Conversation" aria-live="polite">
      {tasks.map((task) => (
        <li key={task.id}>
          <p className="asked">{task.prompt}</p>
          <div className="answer">
            <Status task={task} act={act} />
          </div>
        </li>
      ))}
      <div ref={end} />
    </ol>
  );
}
