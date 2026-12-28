# Plan

States: DONE (built and verified), BUILT (awaiting verification), PARTIAL (some acceptance
criteria passed), BLOCKED (a real dependency), PLANNED. The phases are Mohit's, from the
directive of 2026-12-28.

| ID | Work | Phase | State | Acceptance |
| --- | --- | --- | --- | --- |
| T1 | Core: tasks, store, understanding three languages | 1 | BUILT | Core tests; T6 findings fixed and reviewed |
| T2 | Windows apps, folders, close, volume, search | 1 | BUILT | Each works on Windows |
| T2b | What is open, and switching to a window | 1 | BUILT | `tests/apps.rs` on Windows; Mohit's own question works |
| T3 | Interface, tray, shortcuts, reminders, staying awake | 1 | BUILT | Works on Windows |
| T4 | Windows installer | 1 | BUILT for 0.4.0 | Installs, updates, starts, uninstalls |
| T5 | Hand questions to the ChatGPT and Claude apps | 1 | BUILT | Opens the app with the question copied |
| T6 | Independent review of T1 to T7 | 1 | PARTIAL | No open high findings. The third review confirmed 9 of 13 fixes and left 1 high and 4 medium; those are fixed with its own examples as tests. The review of T8 and the new wording found 1 high, 9 medium and 8 low, and the fifth confirmed those fixes except for Telugu refusals. It found 2 medium and 5 low more, in T7e; fixed, not reviewed again |
| T7 | Voice: push to talk in English, Hindi and Telugu | 4 | BUILT | Mohit speaks 20 commands per language; 18 work, none does the wrong thing |
| T14 | Language model on the computer | 1 | BUILT | 85% of new phrases in each language; under 3 s on Mohit's PC |
| T7e | Freer wording through NVIDIA first, with the model on the computer as fallback | 4 | BUILT | Mohit's key works in the installed app, and a request still works with the network off |
| T8 | UI Automation: read and use controls, takeover detection | 2 | BUILT: names, press, fill in, replace one line and scroll, also in Hindi and Telugu and in free wording; Escape twice stops. 0.7.0 hasn't run on Windows. Its review found nothing critical or high, 3 medium and 5 low; fixed, not reviewed again | Fixture app; every action verified |
| T9 | Workflow executor with approved steps, checks and limits | 3 | PLANNED | Never repeats an uncertain step; needs T8 |
| T7d | Type one window's text into another | 5 | BUILT | 1 million lines on Mohit's PC in Windows 11 Notepad, every character checked |
| T7b | Wake word | 4 | PLANNED | Hears "Hey Jarvis" reliably; under 1% CPU |
| T10 | Screen capture, OCR, redaction, highlighting | 5 | PARTIAL | Reading one window by OCR is built (below); password fields never captured |
| T12 | Teach and repeat workflows | 6 | PLANNED | Replays without AI; needs T8 and T9 |
| T7c | Interface text in Hindi and Telugu | 7 | PLANNED | Mohit reads and corrects it |
| T17 | Measurements, before and after | 8 | PARTIAL | Startup, idle and memory measured in CI; the rest open |
| T11 | Chrome control with a separate profile | later | PLANNED | Scenario 3 with citations |
| T13 | Scheduled work and quiet hours | later | PLANNED | Survives restart |
| T15 | macOS adapter and installer | later | BLOCKED | Needs Mohit's Mac connected |
| T16 | Encrypted backup, export, retention | later | PLANNED | Restore tested |

## Main gaps against OpenUltron, Freefall and Skydive

In the order we close them. The research is in `docs/research/`. Skydive is closed, so
[its announcement](https://openai.com/index/meet-skydive/) is the only source, and nothing
about it was tested here.

| Gap | Who has it | How we close it |
| --- | --- | --- |
| Understanding free wording | All three | T14, on the computer |
| Seeing which windows are open | All three | T2b |
| Using buttons and fields in an app | Freefall, Skydive | T8, through UI Automation rather than pictures: exact, quick without a graphics card, and testable |
| Handing back control when the person moves the mouse; Escape twice to stop | Freefall, Skydive | T8 |
| Several steps in one request | All three | T9, shown first and approved |
| Checking that each step worked | None of them documents it for every step | T8 and T9 |
| Pointing at things on the screen | Skydive | T10 |
| Learning a task by watching | OpenUltron | T12 |
| Starting before the person stops speaking | Skydive | After T7 is proven with Mohit's voice |

Out of reach for now: watching live video of the screen. It needs a large model on
strong hardware, or an online service that gets the screen, which Mohit doesn't allow.

## Known gaps

- Closing Chrome also closes web apps that run in it, such as an installed ChatGPT.
- "Close X" asks even when X isn't an app ("बत्ती बंद करो"). A yes then finds nothing.
- Text read from a picture can have wrong letters: on Windows, none to 0.8% in most tests,
  1.2% in a serif font with bold headings. It says so each time. Colours, bold and
  compressed pictures aren't corrected.
- "I lost my place in that window" stopped Mohit's run at 1,048 lines (2026-12-28, 657deb8).
  Which app it was isn't known. Late images and pages drawn in parts cause it in tests, and
  JARVIS gets over those now. An image that fills the window can still end a run.
  A window that pauses for more than 2 seconds in the middle of drawing a page can still
  give wrong lines, and the check after typing is what may find them. One that gets slow
  only later may end a run a few lines early, which is said. A large picture beside the text
  that changes about once a second makes reading take many times longer.
- Citrix with 1 million rows stopped Mohit's 0.6 three times (2026-12-28, a05980f): "Access is
  denied" after 5,859 lines, "I lost my place" after 13,287, and "That window stopped
  answering". The cause on that PC wasn't recorded. In tests, a window that takes over 1.5
  seconds to answer or freezes gives the last message, and JARVIS gets over that now. None of
  this has run with a real Citrix. 23 to 47 lines a second means 6 to 12 hours for all of it,
  and the check afterwards reads it all again. That check doesn't go on after a freeze: it
  then says that it couldn't finish. A window that is frozen for the first 16 seconds is read as
  one that doesn't scroll, and the answer says that only what was in view was typed.
  Lines that differ by a letter or two, in a picture that isn't sharp, can end a run near the end
  of the text with "I lost my place", because a wrong place fits nearly as well.
- If the text in the target can't be matched with a picture, as when many lines at its end were
  misread, everything is typed again at the cursor, so lines can be there twice. The answer says
  so. The same happens after a restart if the target has text of one's own after the typed one,
  or if typing began below the source's first 3,000 lines and the place is out of view. Typing at the cursor hasn't run on Windows yet.
- A lone return and a lone newline that meet where typing begins or ends become one line ending in
  Notepad++. That needs a text with old Mac line endings. The check then says that it differs.
- Three rare cases of lines that are there twice without a word (last review of 0.6.2, all low): the
  person typed on by hand and only the first of those lines match; a block that arrived late, a
  change above it and a text that repeats itself; and a source of one line that has other text
  right after it in the target.
- JARVIS 0.6.1 used about a third of one processor core on Mohit's PC with nothing to do
  (2026-12-28). The cause isn't proven. The moving circle is a likely one: it also moved while
  JARVIS waited for an answer. Since 0.7.0 it is still then, and drawing it takes 2.5% of a
  core instead of 8 to 11% in Chromium on Linux. Not measured on that PC yet.
- `--quit` closes a running JARVIS from 0.7.0 on, tried on Linux only. Older versions only show
  their window. JARVIS started at the moment it closes doesn't open, and has to be started again.
- With the commands for buttons in its instructions, the model got 128 of the 147 older phrases
  right (126 before) and 5 of 8 new ones.
- Typing begins exactly at the cursor, also when that is at the end of a line that has text. Then
  the first line joins that one.
- From a picture, the right end of a line that is longer than all before it can be missed if
  it first shows on the last turn of the wheel: once in about 1,500 random test pages.
- Going on after a stop, from a picture, can still mix two records of the same form where
  their values differ by one letter in a word ("Jun" and "Jul", "5 mg" and "5 kg"), or in a
  sign or code ("(A+)" and "(A-)", "SW1A 1AA" and "SW1A 1AB"). Those can't be told from
  misreadings, so the answer names the lines and says that they may be from another record.
- From a picture, a lone line is missed if the same line comes a whole turn of the wheel
  later with only blank lines between, or if it is only one narrow letter such as "l". Long blank stretches can end reading with an error.
- A download that was cut off starts again from zero.
- What the language model understands was measured on phrases we wrote. Mohit's own
  wording, and speech recognition mistakes, may do worse.
- Outside Windows, the speech library that the build fetches isn't checked by us.

## Limits on Mohit's PC

Smart App Control blocks unsigned programs, including Rust build scripts and JARVIS.
Mohit turned it off (2026-12-27) to run JARVIS. Suggest turning it back on once
JARVIS is signed: the Microsoft Store signs for free after a review, and Microsoft's
paid signing costs about $10 a month.
