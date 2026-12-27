# Architecture

One desktop process, three crates and a web interface.

| Part | Owns | May not |
| --- | --- | --- |
| `crates/jarvis-core` | Requests, permissions, routing, provider calls, storage | Touch the desktop |
| `crates/jarvis-platform` | Carrying out an `Action` on Windows or macOS | Decide whether it is allowed |
| `apps/desktop/src-tauri` | Window, tray, shortcut, reminders, commands | Hold business rules |
| `apps/desktop/src` | Showing a snapshot, sending requests | Invent state |

The brief suggests eleven runtime agents and thirteen crates. Those roles exist
here as functions and modules, because one process with a few threads does the
job and has fewer ways to fail. Split a crate out when it has real contents.

## Path of a request

1. `intent::parse` matches the whole request against fixed patterns. Arithmetic,
   time, memory, reminders, provider choice, apps, folders and volume end here
   with no AI call.
2. `Engine` saves every question and action in SQLite before starting it.
3. An action runs through `Desktop::run`. If it needs approval, it is stored
   first, and the approval moves that stored action from `awaiting_approval` to
   `running` exactly once.
4. A question goes to the chosen provider, or on automatic to Claude and then
   Codex. Research is the same with the tool's own web search turned on.
5. The outcome is saved, and the interface reloads its snapshot.

## Task states

    queued -> running -> succeeded | failed | cancelled | waiting
    awaiting_approval -> running | cancelled
    waiting -> queued | cancelled

`waiting` means it could work later, for example after a usage limit. It never
resumes by itself, because that would spend allowance unasked.

## Failure analysis

| Event | Result |
| --- | --- |
| Crash during a question | `waiting` at next start; the call stays counted |
| Crash during an action | `failed` at next start, asks the person to check; never repeated |
| Crash before an approval | `cancelled` |
| Two approvals at once | One wins; the action runs once |
| Second copy of JARVIS | It shows the first one's window; a lock file protects the data |
| Provider fails briefly | One retry with backoff and jitter, then the next provider |
| Three failures in a row | Paused 1 minute, doubling to 1 hour, one probe at a time |
| Usage limit | Paused 1 hour, next provider on automatic, otherwise `waiting` |
| Sign-in lost or changed to an API key | Not called; the reason is shown |
| Provider turned off mid-call | The call is killed |
| Stop | Calls are killed and queued work cancelled; an action in progress finishes |
| Tool hangs, floods or leaves children | Time and output limits; the process tree is killed |
| Panic in a task | That task fails; the app continues |

## Service levels

These are targets, not results. Settings measures success and AI answer time from
local data. Tests cover the rest.

| Indicator | Objective |
| --- | --- |
| Finished requests that succeed, 7 days | 95% |
| AI answers under 30 seconds | 95% |
| Requests with a local answer | Under 300 ms |
| Stop ends every call | Within 1 second |
| Actions repeated after a crash | 0 |
| Calls made with an API key | 0. Paid extra usage in the account itself is outside JARVIS's view |
