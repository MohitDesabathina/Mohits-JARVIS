# Mohit's JARVIS

A personal desktop assistant for Windows, and later macOS. Talk or type to it in
English, Hindi or Telugu. It opens and closes apps, sets the volume, does sums,
remembers things, sets reminders, searches the web in your browser, and hands
questions to the ChatGPT and Claude apps.

It is under construction: `docs/PLAN.md` says what works.

- Press Ctrl+Alt+Space to talk and Ctrl+Alt+Backspace to stop everything. The first
  time, it downloads about 530 MB of speech models. Speech is understood on the
  computer and never saved.
- There is no AI inside. It knows many everyday ways to ask for the things above, not
  every possible sentence.
- "Ask ChatGPT ..." opens that app with the question copied. Press Ctrl+V there; the
  answer appears in that app.
- Your data is in `%LOCALAPPDATA%\com.mohitdesabathina.jarvis` on Windows and
  `~/Library/Application Support/com.mohitdesabathina.jarvis` on macOS.
  Uninstalling leaves it there; delete the folder to erase everything.
- Development: `CLAUDE.md`.
