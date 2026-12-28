import type { Phase } from "./api";

export type OrbState = Phase | "listening" | "transcribing" | "speaking" | "error";

const LABEL: Record<OrbState, string> = {
  idle: "Ready",
  listening: "Listening",
  transcribing: "Working out what you said",
  thinking: "Working out what you mean",
  executing: "Working on your computer",
  awaiting_approval: "Waiting for your OK",
  speaking: "Speaking",
  error: "Something needs attention",
};

const TICKS = Array.from({ length: 60 }, (_, index) => index * 6);

/** Shows what the engine is really doing: the state is never invented here. */
export function Orb({ state }: { state: OrbState }) {
  return (
    <div className={`orb orb-${state}`}>
      <svg viewBox="-100 -100 200 200" aria-hidden="true">
        <defs>
          <radialGradient id="core">
            <stop offset="0" className="core-hot" />
            <stop offset="0.45" className="core-mid" />
            <stop offset="1" className="core-edge" />
          </radialGradient>
        </defs>
        <circle r="60" fill="url(#core)" className="core" />
        <g className="ring ring-outer">
          {TICKS.map((angle) => (
            <line
              key={angle}
              y1={angle % 30 === 0 ? -94 : -91}
              y2="-86"
              transform={`rotate(${angle})`}
            />
          ))}
        </g>
        <circle r="78" pathLength="100" className="ring ring-middle" />
        <circle r="68" pathLength="100" className="ring ring-inner" />
      </svg>
      <p role="status">{LABEL[state]}</p>
    </div>
  );
}
