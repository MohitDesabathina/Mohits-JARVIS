import { openUrl } from "@tauri-apps/plugin-opener";
import { memo, useEffect, useRef } from "react";
import Markdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { api, type Task } from "./api";

type Act = (work: Promise<unknown>) => void;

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
      return <p className="quiet">{task.effect ?? "Working on it"}…</p>;
    case "awaiting_approval":
      return (
        <div className="approval" role="alert">
          <p>
            <strong>{task.effect}?</strong>
            {task.effect?.startsWith("Close ") && " Unsaved work in it could be lost."}
          </p>
          <button className="primary" onClick={() => act(api.approve(task.id))}>
            Yes, go ahead
          </button>
          <button onClick={() => act(api.stop(task.id))}>No</button>
        </div>
      );
    case "failed":
      return <p className="problem">{task.error}</p>;
    case "cancelled":
      return <p className="quiet">{task.error ?? "Stopped."}</p>;
    case "succeeded":
      return <Answer text={task.answer ?? ""} act={act} />;
  }
}

export const Conversation = memo(function Conversation({ tasks, act }: { tasks: Task[]; act: Act }) {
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
          <li>Ask ChatGPT to explain recursion</li>
          <li>क्रोम खोलो</li>
          <li>సౌండ్ పెంచు</li>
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
});
