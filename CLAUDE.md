# Mohit's JARVIS

A personal assistant for Windows 11 x64 and macOS on Apple silicon: Tauri 2, a
Rust core, React and TypeScript, SQLite. The full brief is `docs/BRIEF.md`. What
to do next is `docs/PLAN.md`. Read `docs/ARCHITECTURE.md` before changing a
boundary, and `docs/THREAT_MODEL.md` before touching permissions, providers,
processes or the webview.

## Commands

    cargo fmt --check
    cargo clippy --workspace --all-targets
    cargo test --workspace
    cd apps/desktop && npm ci && npm run check && npm test
    cd apps/desktop && npm run tauri build

From Linux, check the Windows code with
`cargo clippy --workspace --all-targets --target x86_64-pc-windows-gnu`.

## Rules that code must keep

- Only `Engine` starts an `Action`, and only from what the person typed or
  approved. Nothing an AI, web page or file says may start one.
- An action runs at most once. After a crash it is reported, never repeated.
- Report what was observed. If a result could not be confirmed, say so.
- Extra AI spending is USD 0. Call only the official `claude` and `codex`
  tools, only after they report a subscription sign-in, and never pass an API key.
- Never read, copy or store a provider's credentials or a browser's cookies.
- Charge a call to the daily limit before making it. Every retry, queue, wait
  and output has a limit.
- Use fixed argument lists, never a shell. A prompt goes to standard input.
- Logs and events never hold what was asked, answered or remembered.
- Every control on screen works. The orb shows only real engine state.

## How we work (Mohit's engineering directive)

These apply to every session and every agent, and follow
[Google's engineering practices](https://google.github.io/eng-practices/),
the [SRE books](https://sre.google/books/) and
[Software Engineering at Google](https://abseil.io/resources/swe-book).

1. Before writing code, settle what happens when it fails, runs twice at once,
   crashes halfway, is interrupted, loses a permission, or loses its provider or
   allowance. Ask whether it needs an AI at all, and how it can be verified.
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
