# Plan

States: DONE (tested here), BUILT (written, not verified on the platform), NEXT, LATER, BLOCKED.

| ID | Work | State | Acceptance |
| --- | --- | --- | --- |
| T1 | Core: tasks, store, understanding three languages | DONE | Core tests |
| T2 | Windows apps, folders, close, volume, search | BUILT | Each works on Windows |
| T3 | Interface, tray, shortcuts, reminders, staying awake | BUILT | Works on Windows |
| T4 | Windows installer | DONE for 0.1.0 | Installs, starts, uninstalls |
| T5 | Hand questions to the ChatGPT and Claude apps | BUILT | Opens the app with the question copied |
| T6 | Independent review of T1 to T7 | NEXT | No open high findings |
| T7 | Voice: push to talk in English, Hindi and Telugu | BUILT | Mohit speaks 20 commands per language; 18 work, none does the wrong thing |
| T7b | Wake word | LATER | Hears "Hey Jarvis" reliably; under 1% CPU |
| T7c | Interface text in Hindi and Telugu | LATER | Mohit reads and corrects it |
| T7d | Type one window's text into another | BUILT | 1 million lines on Mohit's PC in Windows 11 Notepad, every character checked |
| T8 | UI Automation: read and use controls, takeover detection | LATER | Fixture app; every action verified |
| T9 | AI-planned actions through one approval gate | LATER | Prompt-injection suite; needs T8 |
| T10 | Screen capture, OCR, redaction | LATER | Password fields never captured |
| T11 | Chrome control with a separate profile | LATER | Scenario 3 with citations |
| T12 | Teach and repeat workflows | LATER | Replays without AI; needs T8 |
| T13 | Scheduled work and quiet hours | LATER | Survives restart |
| T14 | Local AI fallback | LATER | Only if a small model is usable on a PC with 16 GB and no graphics card |
| T15 | macOS adapter and installer | BLOCKED | Needs Mohit's Mac connected |
| T16 | Encrypted backup, export, retention | LATER | Restore tested |
| T17 | Benchmarks against reference apps | LATER | Same tasks, same PC |

## Known gaps

- Closing Chrome also closes web apps that run in it, such as an installed ChatGPT.
- "Close X" asks even when X isn't an app ("बत्ती बंद करो"). A yes then finds nothing.
- Text read from a picture can have wrong letters: on Windows, none to 0.8% in most tests,
  1.2% in a serif font with bold headings. It says so each time. Colours, bold and
  compressed pictures aren't corrected.
- From a picture, a lone line is missed if the same line comes a whole turn of the wheel
  later with only blank lines between, or if it is only one narrow letter such as "l". Long blank stretches can end reading with an error.
- A model download can't be stopped, only refused before it starts.
- Outside Windows, the speech library that the build fetches isn't checked by us.

## Limits on Mohit's PC

Smart App Control blocks unsigned programs, including Rust build scripts and JARVIS.
Mohit turned it off (2026-12-27) to run JARVIS. Suggest turning it back on once
JARVIS is signed: the Microsoft Store signs for free after a review, and Microsoft's
paid signing costs about $10 a month.
