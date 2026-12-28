# Mohit's JARVIS

A personal assistant for Windows 11 x64 and macOS on Apple silicon: Tauri 2, a
Rust core, React and TypeScript, SQLite. The full brief is `docs/BRIEF.md`. What
to do next is `docs/PLAN.md`. Read `docs/ARCHITECTURE.md` before changing a
boundary, and `docs/THREAT_MODEL.md` before touching permissions, the
microphone, downloads or the webview.

## Commands

    cargo fmt --check
    cargo clippy --workspace --all-targets
    cargo test --workspace
    cd apps/desktop && npm ci && npm run check && npm test
    cd apps/desktop && npm run tauri build
    cargo run --release -p jarvis-voice --example hear -- MODELS FILE.wav...
    cargo run --release -p jarvis-mind --example ask -- FOLDER crates/jarvis-mind/phrases.txt

The language model's library is C++, so the build needs CMake and libclang (LLVM).
On Windows, run `./scripts/speech-library.ps1` first in the same window. Elsewhere,
the build fetches its speech library itself.

From Linux, check the Windows code with
`cargo clippy --workspace --all-targets --target x86_64-pc-windows-gnu`.

## Rules that code must keep

- Only `Engine` starts an `Action`, and only from what the person typed, said or
  approved. Nothing a web page, file or other app says may start one.
- An action runs at most once. After a crash it is reported, never repeated.
- Report what was observed. If a result could not be confirmed, say so.
- A language model only suggests one command from a closed list, for
  words the fixed patterns don't settle. `from_command` reads it strictly. It never sees
  a window, page or file, and everything it suggests keeps the usual approvals.
- When a reminder's time is in any doubt, ask. A wrong day is worse than a question.
- Freer wording goes to one online model first, at NVIDIA, if Mohit saved a key (Mohit,
  2026-12-28). It gets the words of that request and nothing else, never a window, file,
  sound or memory. Whenever it fails, the model on the computer takes over. The key lives
  only in the system's own store: never in code, logs, tests, the database or the window.
- JARVIS calls no other online AI service. ChatGPT and Claude are apps it opens (Mohit,
  2026-12-27), and it never types into them, reads them, or touches their sign-ins.
- Never read, copy or store credentials or a browser's cookies.
- The microphone is on only while the window says Listening. Sound stays in memory,
  on this computer.
- Every speech and language model is pinned by address, size and SHA-256, and so is the Windows
  speech library by SHA-256.
- Every retry, queue, wait and output has a limit.
- Use fixed argument lists, never a shell.
- Logs and events never hold what was asked, answered or remembered.
- A new phrase needs a test in each language it is added to.
- Every control on screen works. The orb shows only real engine state.

## How we work (Mohit's engineering directive)

These apply to every session and every agent, and follow
[Google's engineering practices](https://google.github.io/eng-practices/),
the [SRE books](https://sre.google/books/) and
[Software Engineering at Google](https://abseil.io/resources/swe-book).

1. Before writing code, settle what happens when it fails, runs twice at once,
   crashes halfway, is interrupted, or loses a permission. Ask whether it needs an AI at all, and how it can be verified.
2. For each feature: requirements, design, failure analysis, code, unit and
   integration tests, independent review, security and performance checks,
   regression tests, acceptance. Skip only stages that don't apply.
3. An agent that did not write a change reviews it, and tries to break it. Each
   finding has an ID, severity, file and line, explanation, correction and
   acceptance test. The reviewer confirms the fix.
4. For each defect: reproduce it, find the root cause, write a failing test, fix
   it, run related tests, get it reviewed, update the docs, commit. After three
   failed attempts at one cause, rethink the approach.
5. Test critical operations for success, refusal, limits, concurrency and
   recovery. Use property tests for parsers and security boundaries.
6. Never invent a result, hide an error, disable a test or silence a warning to
   get a pass. Mark what was not verified as unverified.
7. Prefer simple, deterministic code. A new dependency, service, agent or
   abstraction needs a reason in `docs/DECISIONS.md`.
8. No release with a known critical or high-severity defect. The checklist is
   `docs/RELEASE.md`.
9. Decide routine engineering questions yourself. Ask Mohit only about sign-ins,
   system permissions, another computer, spending, sensitive actions,
   publishing or licensing.
