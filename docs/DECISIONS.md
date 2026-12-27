# Decisions

**Tauri 2, Rust, React, SQLite.** Mohit's preferred stack. Small installer, one
language for all privileged code.

**Threads, not Tokio, in the core.** Little runs at once. Tauri brings its own
runtime for the window.

**No AI providers** (Mohit, 2026-12-27, replacing the brief's section 24). ChatGPT and
Claude are ordinary apps. JARVIS copies the question and opens the app, and the person
pastes it. It doesn't type or read there, which keeps to the providers' terms and
needs no setup. The price is that JARVIS itself understands only the phrasings it was
given. Questions it can't answer go to a web search.

**Speech runs on the computer.** It is free, private and works offline. Whisper base
handles English. Whisper small dropped and misheard Hindi in our tests, so Hindi and
Telugu use AI4Bharat's IndicConformer, converted by two small GitHub projects and
pinned by hash. Telugu is unproven here: its publisher reports about one word in four
wrong, and we had only a robotic test voice.

**A better English model waits for real speech.** On 16 clips of synthetic Indian-accented
English, NVIDIA's Parakeet 0.6B heard more than Whisper base and was as fast, but it adds
480 MB and Whisper must stay to tell languages apart. Switch if Mohit's own voice shows
that base isn't good enough.

**Push to talk, no wake word yet.** The wake-word model missed most of our "Hey
Jarvis" recordings, and an always-on microphone needs to be worth it.

**The Windows build links the C runtime statically**, because the ready-made speech
library does.

**Closing an app always asks.** It can lose work. Opening one never does.

**A window's text is read and entered directly where it can be**, not by screenshots
and simulated keys, which are far slower and make mistakes. Simulated keys also go to
whichever window is in front, so a click halfway would send the text elsewhere. The
price is that JARVIS types only into Windows' standard text areas and Scintilla: not
into browsers, Word, ChatGPT or Claude. It never reads those last two either.

**Pictures are read with Windows' own text recognition.** It is on every Windows 11
computer, needs no download and sends nothing away. It doesn't read Hindi or Telugu.

**Letters are corrected by their shape, without a model of our own.** Comparing them with
the computer's own fonts is exact, explains itself and needs no download. A trained model
would add a dependency and still guess. Its price: only text in a common font, at one
main size, gets better.

**Reference code.** Nothing was copied. EricTechPro/jarvis is AGPL, so it is for
ideas only. OpenUltron is a renamed fork of Stanford's OpenJarvis (Apache 2.0).

## Dependencies

| Dependency | Purpose |
| --- | --- |
| rusqlite (bundled) | SQLite with full-text search, same version everywhere |
| serde, serde_json | Typed data between store and interface |
| jiff | Correct local time and daylight saving for reminders |
| windows | Windows apps, windows, volume, clipboard and staying awake |
| sherpa-onnx | Runs the speech models |
| cpal | Microphone on Windows and macOS |
| ureq, sha2, bzip2, tar | Fetch, check and unpack the speech models |
| tauri and its official plugins | Window, tray, shortcut, notifications, startup, links |
| react, react-dom | Interface |
| react-markdown, remark-gfm | Shows answers without ever rendering raw HTML |
| proptest, tempfile, vitest, jsdom, @testing-library/react | Tests only |
