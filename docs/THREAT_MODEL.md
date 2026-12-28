# Threat model

**Protects:** Mohit's files, accounts, private text, voice and control of the
computer. **Trusts:** Mohit and the operating system. **Does not trust:** web pages,
window titles, downloads, sounds that aren't Mohit, or files in the current folder.
Malware already running as Mohit is out of scope: it can do anything JARVIS can.

| Threat | Control | Tested |
| --- | --- | --- |
| A page or app tells JARVIS to act | Only typed or spoken requests reach `Engine::submit` | By reading |
| Someone else, or a video, speaks a command | The microphone is on only after a button or shortcut, and shows it. There is no speaker recognition: anyone nearby can be heard while it listens | No |
| Misheard words do harm | Closing asks first; nothing can delete, buy or send | `tests/engine.rs` |
| The language model suggests something harmful | It can only write commands of a closed list. Closing, reminders, searches, memories and questions for other apps ask first; apps must exist; "don't" is checked separately | `freer_wording_goes_through_the_same_rules` |
| Private words reach NVIDIA | Only with a key saved, only requests the fixed patterns don't settle, and only their words. Common words for secrets, reminders and memories, and long numbers, stay here. Other personal words can still go | `it_sends_only_the_request…`, `private_words_stay_here` |
| The NVIDIA key leaks | Windows Credential Manager holds it. It is sent only to NVIDIA's address over HTTPS, without following redirects, and never shown, logged or saved elsewhere | `a_secret_is_kept…` on Windows, `any_failure_rests_it…` |
| A window's title carries a link or an instruction | Titles are only shown, as plain text, and never reach the language model | `it_says_what_is_open` |
| Speech is recorded or leaked | Sound is held in memory and dropped; no code saves or sends it | By reading |
| A changed model or library | Fixed address, size and SHA-256 | `only_the_expected_file_is_accepted` |
| A damaged model or saved state ends the app each time | Hashes are checked after any opening that didn't finish; it gives up after three | `a_model_that_ended_the_app…`, `a_damaged_state…` (with the real model) |
| JARVIS presses or fills in the wrong thing | A yes for each; the exact name in one window; checked again right before; never twice; no password or secret fields, terminals or password managers | `controls_are_found…` on Windows, `pressing_and_typing…` |
| A model archive writes elsewhere | Only three known names are taken, into one folder | `unpacks_by_name…` |
| Script or tracking in text on screen | No raw HTML, no images, https links only, strict content security policy | `an answer can't run script…` |
| Command injection | No shell; web searches are percent-escaped | Platform tests |
| A question leaks | A web search or an "ask" goes to that site or app, as the person asked. The copied question stays on the clipboard | No |
| Typing out a text destroys or leaks other text | Text that is there stays: typing only adds, after an earlier run's text or at the cursor, and never replaces a selection. Only between the only two windows in view; password boxes, ChatGPT and Claude are refused. Pictures of a window stay in memory, and one that hides its picture is left alone. The text is never logged or saved | `text_of_ones_own_stays_and_typing_begins_at_the_cursor`, `another_text_or_a_gap_is_refused` |
| An approval is reused or altered | The stored action runs, once, within 10 minutes | `an_approval_works_once_and_expires` |
| A secret is saved as a memory | Obvious passwords and keys are refused. This catches common forms, not all | `memories_are_found…` |
| Someone reads the data file | Per-user folder. It is **not encrypted**; use BitLocker or FileVault | No |
| A bad dependency | Lockfiles, pinned build actions, npm and Rust dependency audits in CI | CI |
