# Architecture

One desktop process, six crates and a web interface.

| Part | Owns | May not |
| --- | --- | --- |
| `crates/jarvis-core` | Understanding requests, permissions, storage | Touch the desktop |
| `crates/jarvis-platform` | Carrying out an `Action` on Windows or macOS | Decide whether it is allowed |
| `crates/jarvis-mind` | Suggesting a command for freer wording | Act, answer, or see anything but the request |
| `crates/jarvis-download` | Fetching and checking large files | Fetch anything that isn't pinned |
| `crates/jarvis-voice` | Microphone, speech models, speech to text | Act on what it hears |
| `apps/desktop/src-tauri` | Window, tray, shortcuts, reminders, commands | Hold business rules |
| `apps/desktop/src` | Showing a snapshot, sending requests, speaking replies | Invent state |

The brief suggests eleven runtime agents and thirteen crates. Those roles exist
here as functions and modules, because one process with a few threads does the
job and has fewer ways to fail. Split a crate out when it has real contents.

## Path of a request

1. Speech becomes text in `Voice::listen`. The interface then submits it as if it
   had been typed.
2. `intent::parse` matches the whole request against fixed patterns, in English
   first and then in Hindi and Telugu (`indic.rs`), in their own or Latin letters.
   What they don't settle goes to the language model, if it is installed.
3. `Engine` saves every action in SQLite before starting it.
4. An action runs through `Desktop::run`. If it needs approval, it is stored first,
   and a click or a spoken yes moves that stored action from `awaiting_approval` to
   `running` exactly once.
5. The outcome is saved, and the interface reloads its snapshot.

A question JARVIS can't answer becomes a web search in the default browser. "Ask
ChatGPT" and "ask Claude" copy the question and open that app, or its website.

## Speech

Talking starts two things at once: the microphone, and loading one model per chosen
language. Silero's detector ends the request after a pause. Each model then writes
down what it heard. The first text the engine understands as a command wins.
Otherwise Whisper's language guess decides. The models are dropped afterwards, so
JARVIS uses no extra memory between requests.

## Typing from one window into another

"Type the text from the right window into the left one" (`jarvis-core/src/retype.rs`)
works between exactly two windows in view, side by side. JARVIS's own window doesn't
count. The target must be Notepad, Notepad++ or another window with Windows' own text area.
Text that is there already always stays (see "Text that is there already" below). The text comes from the most exact source that the window has:

| Source | Read with | Exact |
| --- | --- | --- |
| Text areas: Notepad, Notepad++ | `WM_GETTEXT`, all at once (`windows/panes.rs`) | Yes |
| Web pages and documents | UI Automation, all at once, with what is out of sight (`windows/document.rs`) | Yes |
| Anything else, such as Citrix | Pictures and the mouse wheel (`windows/screen.rs`) | No |

`retype.rs` adds blocks of up to 4 million units to the target with `EM_REPLACESEL`,
checks the target before each one, and compares all of it at the end.

From pictures, `picture.rs` takes what moved when the wheel turned as the text, and
finds how many rows it moved by. It cuts between lines, so each row is read once, by
Windows' own text recognition, on this computer. Three readers work while the window
scrolls on. It starts from what is in view. If the person uses the mouse or covers the
window, it waits until nobody has touched the computer for 3 seconds. It waits 10 minutes
at most in one run, and one minute for a window that stays covered. It goes on only if
the window then looks as it did before, and never brings it back to the front, because
the person may be typing elsewhere. While Windows is locked or asks for permission, no
program may use the mouse, so it waits for that too, up to an hour in one run.

Every text is checked once it is typed, and "check if everything typed is correct" does
the same later. An exact text is compared whole. For a picture, the window is scrolled to
its beginning and read again with larger letters, and `follow.rs` compares the two
readings line by line. A mistake made both times isn't found, and the answer says so.

If a part of the page is still as it was, the window hasn't drawn all of it, so JARVIS
waits for the rest, up to 2 seconds. The first page always gets those 2 seconds. If a part
came late there, every page of that window does. If the next page can't be joined to the last one, as
when an image loads late, it scrolls back, finds the last lines that it typed and goes on
in the same run (`picture::read_on`). It does the same when the window shows nothing new
for 10 seconds, as when a remote desktop stalls. It gives up after 6 tries in a row that lead
to nothing new, with growing waits between them that add up to about 3 minutes. Such a run is checked as strictly as one that goes on after a stop.

A remote desktop can lose a turn of the wheel or answer late. So the end of the text counts only
if the window still scrolls back and three more turns down show nothing new. If the view isn't
where it was after that, JARVIS brings it back, or finds the place by the text.

### Text that is there already

JARVIS never asks for an empty window (Mohit, 2026-12-28) and never replaces text. It tries, in
this order:

1. Go on after what it typed last. It remembers that place while it runs, as numbers and a hash
   of the text, never the text, so it finds it even between other text. After a restart or a
   change by hand, the whole text in the target counts as typed before.
2. From a picture, if the target begins as the source does and then has lines of its own, go on
   after those, again from the last line that was surely the same. A line may be there twice,
   none is missing, and the answer says so.
3. Type everything at the cursor, or after a selection. A picture is then read from the
   beginning of its window, because the search for the place went there.

After a stop, asking again goes on. An exact text goes on only if the target holds
exactly its beginning. For a picture, `follow.rs` finds the lines in view among those
that were typed, follows them to the end and types what comes after. If the place isn't
certain, as when the same lines repeat or it is out of view, it reads once more from the
beginning of the window. If that doesn't settle it, the text counts as another one and typing
begins at the cursor. In a text that JARVIS doesn't remember typing, it looks for the place in the
first 3,000 lines only, so that this takes minutes and not hours. After going on,
it reports success only if the check finds the same lines on both sides: none missing, extra
or above, and none that differ by more than a misreading, as another record of the same form
does. Otherwise it says that it isn't sure.

Recognition alone mistakes or drops some letters every time. On a screen, one letter is
drawn with the same pixels over and over, so `letters.rs` names each shape once, from
what recognition said about all its copies, and compares it with letters that
`windows/fonts.rs` draws in this computer's fonts. A word is corrected only if all its
shapes look like that font at that size. Other words, such as headings and bold ones,
stay as they were read, and so does everything if the picture is compressed or fewer
than half of the letters look like one font. No letter that was read is dropped unless
another takes its place. Each page has a limit of comparisons. A browser's page is typed
only after the browser has said again that it isn't an assistant's.

## Task states

    queued -> running -> succeeded | failed | cancelled
    awaiting_approval -> running | cancelled

## Failure analysis

| Event | Result |
| --- | --- |
| Crash during an action | `failed` at next start, asks the person to check; never repeated |
| Crash before an approval | `cancelled` |
| Two approvals at once | One wins; the action runs once |
| Second copy of JARVIS | It shows the first one's window; a lock file protects the data |
| Stop | The microphone turns off and queued work is cancelled; a short action in progress finishes |
| Panic in a task | That task fails; the app continues |
| No microphone, or it is blocked, busy or unplugged | A message says which |
| Nobody speaks for 8 seconds | It stops listening and says it heard nothing |
| Speech never pauses | It ends after 28.8 seconds and uses what it has |
| Download cut off or changed | Refused; it is not marked as installed |
| NVIDIA is slow, refuses or is unreachable | After 5 seconds the model on the computer is asked instead, and NVIDIA is left alone for a minute. Settings says so, and says if the key is refused |
| The language model is missing, slow, damaged or wrong | Each request gives up after 12 seconds and says so if the model failed. Opening the model comes on top: 2 to 3 seconds, or about 20 after an update of its instructions or a damaged state. A wrong suggestion asks before it closes, reminds, searches, remembers or asks another app |
| Little free memory | The language model isn't loaded |
| A download stands still for a minute | It ends with a message |
| Words misheard | An unknown request is answered with help; closing an app still asks |
| Stop, or a closed window, while typing out a text | Reading, or the block under way, finishes first. Then it ends and says how much is there |
| The person types in the target meanwhile | It stops, or the final comparison fails; either is reported |
| An app takes over 60 seconds to answer one message | Reported as failed; the block under way may still arrive |
| JARVIS crashes while typing out a text | Part of the text stays; reported at next start, never repeated |
| Reminder notice fails | Tried again |

## Service levels

These are targets, not results.

| Indicator | Objective |
| --- | --- |
| Finished requests that succeed, 7 days | 95% |
| Requests with a local answer | Under 300 ms |
| End of speech to text, on Mohit's PC | Under 2 seconds |
| Stop turns the microphone off | Within 1 second |
| Actions repeated after a crash | 0 |
| Recorded test commands understood, per language | 18 of 20, with no wrong action |
