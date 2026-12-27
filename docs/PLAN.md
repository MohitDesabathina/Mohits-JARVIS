# Plan

States: DONE (tested here), BUILT (written, not verified on the platform), NEXT, LATER, BLOCKED.

| ID | Work | State | Acceptance |
| --- | --- | --- | --- |
| T1 | Core: tasks, store, routing, providers | DONE | Core tests |
| T2 | Windows apps, folders, close, volume | BUILT | Each works on Windows |
| T3 | Interface, tray, stop shortcut, reminders | BUILT | Works on Windows |
| T4 | Windows installer from CI | NEXT | Installs, starts, uninstalls |
| T5 | Claude and Codex answer a real question | BLOCKED | Needs both command-line tools installed and signed in |
| T6 | Independent review of T1 to T4 | NEXT: two rounds done, last corrections unconfirmed | No open high findings |
| T7 | Voice: push to talk, local transcription, then wake word | LATER | Works offline in English and Hindi; latency measured |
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

## Limits on Mohit's PC

Smart App Control blocks unsigned programs there, including Rust build scripts and
JARVIS itself. Mohit chose to keep it on (2026-12-27), so Windows builds and checks
run in CI. JARVIS can run on that PC once it is signed: the Microsoft Store signs for
free after a review, and Microsoft's paid signing costs about $10 a month.
