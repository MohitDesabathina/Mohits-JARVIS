# Mohit's JARVIS

A personal desktop assistant for Windows and macOS. It opens apps, sets the
volume, does sums, remembers things and sets reminders without an AI, and asks
Claude or ChatGPT through your own subscriptions when you turn them on.

It is under construction: `docs/PLAN.md` says what works.

- Installing the AI tools: [Claude Code](https://code.claude.com/docs/en/setup),
  [Codex CLI](https://developers.openai.com/codex/cli). Sign in to each once with
  `claude auth login` and `codex login`.
- Your data is in `%LOCALAPPDATA%\com.mohitdesabathina.jarvis` on Windows and
  `~/Library/Application Support/com.mohitdesabathina.jarvis` on macOS.
  Uninstalling leaves it there; delete the folder to erase everything.
- Development: `CLAUDE.md`.
