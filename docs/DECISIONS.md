# Decisions

**Tauri 2, Rust, React, SQLite.** Mohit's preferred stack. Small installer, one
language for all privileged code.

**Threads, not Tokio, in the core.** At most two AI calls run at once and each
waits on one process. Tauri brings its own runtime for the window.

**Subscriptions through the official tools.** Anthropic's
[legal page](https://code.claude.com/docs/en/legal-and-compliance) allows a
person to sign in to the unmodified Claude Code with their own plan, and forbids
an app from offering that login or passing plan credentials on for its users.
`claude -p` [counts against plan limits](https://support.claude.com/en/articles/15036540).
Codex is [included in ChatGPT plans](https://help.openai.com/en/articles/11369540).
So JARVIS runs the tools on Mohit's own computer and never handles a sign-in. It
is personal software: giving it to other people needs a fresh look at the terms.

**Web research uses the tools' own search.** It is supported, gives sources and
needs no scraping. Reading pages in Chrome comes with browser control.

**Allowance is shown as unknown.** Neither tool reports it in the mode we use.

**Closing an app always asks.** It can lose work. Opening one never does.

**No AI-driven actions yet.** They need the approval, takeover and verification
work in `docs/PLAN.md` first.

**Reference code.** Nothing was copied. EricTechPro/jarvis is AGPL, so it is for
ideas only. OpenUltron is a renamed fork of Stanford's OpenJarvis (Apache 2.0).

## Dependencies

| Dependency | Purpose |
| --- | --- |
| rusqlite (bundled) | SQLite with full-text search, same version everywhere |
| serde, serde_json | Typed data between store, tools and interface |
| jiff | Correct local time and daylight saving for reminders |
| libc, windows | Process-tree control; Windows apps, windows and volume |
| tauri and its official plugins | Window, tray, shortcut, notifications, startup, links |
| react, react-dom | Interface |
| react-markdown, remark-gfm | Shows answers without ever rendering raw HTML |
| proptest, tempfile, vitest, jsdom, @testing-library/react | Tests only |
