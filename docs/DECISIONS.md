# Decisions

**Tauri 2, Rust, React, SQLite.** Mohit's preferred stack. Small installer, one
language for all privileged code.

**Threads, not Tokio, in the core.** Little runs at once. Tauri brings its own
runtime for the window.

**No AI providers** (Mohit, 2026-12-27, replacing the brief's section 24). ChatGPT and
Claude are ordinary apps. JARVIS copies the question and opens the app, and the person
pastes it. It doesn't type or read there, which keeps to the providers' terms and
needs no setup. Questions JARVIS can't answer go to a web search.

**A language model on the computer, for freer wording** (Mohit, 2026-12-28). It turns what
was said into one command of a closed list. It doesn't answer questions, because small
models make facts up, and it doesn't act. Fixed patterns come first: they are instant and
always the same. Of four free models, measured on 116 phrases in the three languages on
four cores without a graphics card:

| Model | Right | Average | Download |
| --- | --- | --- | --- |
| Gemma 4 E2B | 99 | 1.0 s | 2.6 GB |
| Qwen 3.5 2B | 76 | 0.7 s | 1.3 GB |
| Qwen 3.5 0.8B | 40 of 64 | 0.6 s | 0.5 GB |
| Gemma 3 1B | 21 of 64 | 0.7 s | 0.8 GB |

Gemma 4 then got 28 of 31 new phrases right. It peaks at 4.2 GB of memory, part of which
Windows can take back, and is dropped after 5 idle minutes. It is Apache 2.0. The file
comes from Docker Hub, because it is free, has fixed addresses, and we could check it.

**A reminder in doubt is asked about.** Four reviews in a row found wordings that set the
wrong day, so listing them all doesn't work. Now anything left over that may say when
turns the reminder into a question.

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

**A reminder is set at once only on a day the person said, or later today.** Nobody can
list every way to name a day ("on payday", "Sankranti ki"), as three reviews showed. So
when the time has passed today and no day was said, JARVIS shows the day it would use and
asks. Words that look like a date or a repeat make it ask too. What remains is a reminder
for another day that comes too early, today, and its answer names that day.

**Only plain questions about facts are searched for unasked.** "Can u see my screen" once
went to Google. A question with "you", "my" and the like may be a request, so it goes to
the language model, and what that wants to search for asks first.

**Buttons and fields are used through UI Automation, never with simulated clicks or
keys.** So nothing can land in another window. Pressing and typing always ask, because a
button can send or delete. Only the exact name counts, in one window, once, and text goes
only into an empty field. Terminals, password managers, ChatGPT and Claude are off limits.

**An online model at NVIDIA is asked first, and the one on the computer takes over.**
Mohit chose this on 2026-12-28 and allows only the words of a request to leave the
computer. On 49 made-up requests, Qwen 4 35B at NVIDIA got 48 right in about 0.9 s and
Gemma on the computer 43 in 1.6 s; 20 of them were first refused for coming too fast.
After 5 seconds or any failure the computer's own model does the work, and NVIDIA is left
alone for a minute, or for ten if it refuses the key. NVIDIA's free access is for tests only (trial terms of 2025-09-19, 1.2
and 1.4) and takes no personal information (4.3). Mohit was told, and chose it over Groq,
whose terms don't limit it to tests. So requests with common words for passwords,
reminders and memories stay on the computer. That can't catch everything personal.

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

**A picture is read twice.** Mohit asked for a check after every run. The second reading
uses another letter size, so it is a real second opinion, but it doubles the time. It
only reports: which of two readings is right can't be known, so nothing is changed.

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
| llama-cpp-2 | Runs the language model inside JARVIS, so there is no second program |
| notify-rust | Notices that report failure, which Tauri's plugin doesn't |
| ureq, sha2, bzip2, tar | Fetch, check and unpack the speech models |
| tauri and its official plugins | Window, tray, shortcut, notifications, startup, links |
| react, react-dom | Interface |
| react-markdown, remark-gfm | Shows answers without ever rendering raw HTML |
| proptest, tempfile, vitest, jsdom, @testing-library/react | Tests only |
