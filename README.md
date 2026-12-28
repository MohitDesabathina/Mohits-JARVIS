# Mohit's JARVIS

A personal desktop assistant for Windows, and later macOS. Talk or type to it in
English, Hindi or Telugu. It opens and closes apps, sets the volume, does sums,
says which windows are open and switches between them, remembers things, sets reminders, searches the web in your browser, and hands
questions to the ChatGPT and Claude apps.

It is under construction: `docs/PLAN.md` says what works.

- Press Ctrl+Alt+Space to talk and Ctrl+Alt+Backspace to stop everything. While JARVIS
  is doing something, pressing Escape twice stops it too. The first
  time, it downloads about 530 MB of speech models. Speech is understood on the
  computer and never saved.
- It knows many everyday ways to ask for the things above. For freer wording it can use
  a language model that runs only on the computer: a free download of 2.6 GB, offered
  once and later found in Settings. It uses up to 4 GB of memory while it works.
- With an NVIDIA key in Settings, a larger online model is asked first and the one on the
  computer takes over whenever it fails. NVIDIA gets only the words of that request.
  Its free access is for testing and allows no personal information.
- "Ask ChatGPT ..." opens that app with the question copied. Press Ctrl+V there; the
  answer appears in that app.
- Your data is in `%LOCALAPPDATA%\com.mohitdesabathina.jarvis` on Windows and
  `~/Library/Application Support/com.mohitdesabathina.jarvis` on macOS.
  Uninstalling leaves it there; delete the folder to erase everything.
- Development: `CLAUDE.md`.
