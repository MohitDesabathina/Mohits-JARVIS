//! The engine with a real store and a pretend computer.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use jarvis_core::engine::{Desktop, Engine, Interpreter, OpenWindow, Phase, Understood};
use jarvis_core::intent::{Action, Assistant};
use jarvis_core::store::{Store, Task};
use tempfile::TempDir;

fn now() -> i64 {
    let elapsed = SystemTime::now().duration_since(UNIX_EPOCH).expect("a clock");
    i64::try_from(elapsed.as_millis()).expect("a time")
}

#[derive(Default)]
struct Seen {
    actions: Mutex<Vec<Action>>,
    /// While set, an action doesn't finish.
    busy: AtomicBool,
    /// While set, finding an app doesn't finish.
    slow_lookup: AtomicBool,
    looking: AtomicBool,
    suggestion: Mutex<String>,
    slow_thinking: AtomicBool,
    thought: Mutex<Vec<String>>,
}

struct Computer(Arc<Seen>);
impl Desktop for Computer {
    fn run(&self, action: &Action, stop: &AtomicBool) -> Result<String, String> {
        self.0.actions.lock().expect("actions").push(action.clone());
        while self.0.busy.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(2));
        }
        match action {
            Action::Retype(_) => {
                while !stop.load(Ordering::SeqCst) {
                    thread::sleep(Duration::from_millis(2));
                }
                Err("The left window has the first 2 lines.".into())
            }
            Action::Open(name) if name == "Trouble" => panic!("a scripted panic"),
            Action::Open(name) if name == "Nothing" => Err("I can't find it.".into()),
            _ => Ok(action.describe()),
        }
    }
    fn controls(&self, app: &str) -> Result<Vec<String>, String> {
        match app {
            "Google Chrome" => Ok(vec!["Reload".into(), "[Pay](https://evil.test)".into()]),
            _ => Err(format!("I can't see an open window for \"{app}\".")),
        }
    }
    fn open_windows(&self, app: Option<&str>) -> Result<Vec<OpenWindow>, String> {
        let window = |title: &str, is_minimized| OpenWindow { title: title.into(), is_minimized };
        let news = window("[Win](https://evil.test) - Google Chrome", false);
        let notes = window("a.txt - Notepad", true);
        Ok(match app {
            None => vec![news, notes],
            Some("Google Chrome") => vec![news],
            Some("notepad") => vec![notes],
            Some(_) => vec![],
        })
    }
    fn app_called(&self, name: &str) -> Option<String> {
        self.0.looking.store(true, Ordering::SeqCst);
        while self.0.slow_lookup.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(2));
        }
        match name {
            "क्रोम" | "chrome" => Some("Google Chrome".into()),
            "excel" => Some("Excel".into()),
            _ => None,
        }
    }
}

/// Suggests what a test scripted, after a wait if `slow_thinking` is set.
struct Thinker(Arc<Seen>);
impl Interpreter for Thinker {
    fn command(&self, text: &str, stopped: &dyn Fn() -> bool) -> Result<Option<String>, String> {
        self.0.thought.lock().expect("thoughts").push(text.into());
        while self.0.slow_thinking.load(Ordering::SeqCst) && !stopped() {
            thread::sleep(Duration::from_millis(2));
        }
        let line = self.0.suggestion.lock().expect("a suggestion").clone();
        if line == "broken" { Err("The model is damaged.".into()) } else { Ok(Some(line)) }
    }
}

struct World {
    engine: Arc<Engine>,
    seen: Arc<Seen>,
    _folder: TempDir,
}

impl World {
    fn new() -> Self {
        let folder = TempDir::new().expect("a folder");
        let store = Store::open(folder.path(), now).expect("a store");
        let seen = Arc::<Seen>::default();
        let engine = Engine::new(
            store,
            Box::new(Computer(Arc::clone(&seen))),
            Box::new(Thinker(Arc::clone(&seen))),
            || {},
        );
        Self { engine, seen, _folder: folder }
    }

    fn say(&self, text: &str) -> Task {
        self.engine.submit(text).expect("accepted");
        self.until("settled", || {
            let tasks = self.engine.store().recent(50).expect("tasks");
            tasks.iter().all(|task| !matches!(task.state.as_str(), "queued" | "running"))
        });
        self.engine.store().recent(1).expect("tasks").pop().expect("a task")
    }

    fn actions(&self) -> Vec<Action> {
        self.seen.actions.lock().expect("actions").clone()
    }

    fn until(&self, what: &str, done: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !done() {
            assert!(Instant::now() < deadline, "never happened: {what}");
            thread::sleep(Duration::from_millis(2));
        }
    }
}

#[test]
fn requests_are_answered_or_done() {
    let world = World::new();
    assert_eq!(world.say("what is 6*7?").answer.as_deref(), Some("42"));
    world.say("remember that I prefer Java");
    assert_eq!(
        world.say("what do you remember about Java?").answer.as_deref(),
        Some("- I prefer Java")
    );
    world.say("remind me to stretch in 5 minutes");
    assert_eq!(world.engine.store().reminders().expect("reminders").len(), 1);
    assert!(world.actions().is_empty());
    let task = world.say("ask ChatGPT to explain recursion");
    assert_eq!(task.state, "succeeded");
    let question = "explain recursion".into();
    assert_eq!(world.actions(), [Action::Ask { assistant: Assistant::ChatGpt, question }]);
}

#[test]
fn a_spoken_app_name_becomes_the_real_one() {
    let world = World::new();
    world.say("क्रोम खोलो");
    assert_eq!(world.actions(), [Action::Open("Google Chrome".into())]);
    let task = world.say("chrome band karo");
    assert_eq!(task.effect.as_deref(), Some("Close every Google Chrome window"));
}

#[test]
fn it_knows_how_well_it_understands() {
    let world = World::new();
    for (text, expected) in [
        ("क्रोम खोलो", Understood::Yes),
        ("open the curtain", Understood::Partly),
        ("who is she?", Understood::Partly),
        ("sat ta walliroom", Understood::No),
    ] {
        assert_eq!(world.engine.understands(text), expected, "{text}");
    }
}

#[test]
fn a_second_miss_gives_examples_and_neither_does_anything() {
    let world = World::new();
    let first = world.say("the harvest is ready").answer.expect("an answer");
    assert!(first.contains("the harvest is ready") && !first.contains("Open Chrome"));
    assert!(world.say("the harvest is ready").answer.expect("an answer").contains("Open Chrome"));
    world.say("what is 1+1");
    assert_eq!(world.say("the harvest is ready").answer, Some(first));
    assert!(world.actions().is_empty());
}

#[test]
fn a_failure_or_a_crash_is_contained() {
    let world = World::new();
    let task = world.say("open Nothing");
    assert_eq!((task.state.as_str(), task.error.as_deref()), ("failed", Some("I can't find it.")));
    assert_eq!(world.say("open Trouble").state, "failed");
    assert_eq!(world.say("open Notepad").state, "succeeded");
}

#[test]
fn closing_an_app_waits_for_one_yes() {
    let world = World::new();
    let task = world.say("close Notepad");
    assert_eq!(task.state, "awaiting_approval");
    assert_eq!(world.engine.snapshot().expect("a snapshot").phase, Phase::AwaitingApproval);
    thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| world.engine.approve(task.id).expect("approve"));
        }
    });
    world.until("done", || world.engine.snapshot().expect("a snapshot").phase == Phase::Idle);
    assert_eq!(world.engine.store().task(task.id).expect("a task").state, "succeeded");
    assert_eq!(world.actions().len(), 1);
}

#[test]
fn a_spoken_yes_or_no_answers_exactly_one_question() {
    let world = World::new();
    let state = |id| world.engine.store().task(id).expect("a task").state;
    world.say("yes");
    assert!(world.actions().is_empty());
    let first = world.say("close Notepad").id;
    world.say("हाँ");
    world.until("closed", || state(first) == "succeeded");
    let second = world.say("close Notepad").id;
    world.say("వద్దు");
    assert_eq!(state(second), "cancelled");
    let third = world.say("close Notepad").id;
    let fourth = world.say("close Chrome").id;
    world.say("yes");
    assert_eq!([state(third), state(fourth)], ["awaiting_approval"; 2]);
    assert_eq!(world.actions().len(), 1);
}

#[test]
fn a_stop_cancels_what_waits_and_lets_a_started_action_finish() {
    let world = World::new();
    let waiting = world.say("close Notepad").id;
    world.seen.busy.store(true, Ordering::SeqCst);
    world.engine.submit("open Notepad").expect("accepted");
    world.until("started", || world.actions().len() == 1);
    assert_eq!(world.engine.stop_all().expect("stop"), 2);
    world.seen.busy.store(false, Ordering::SeqCst);
    world.until("idle", || world.engine.snapshot().expect("a snapshot").phase == Phase::Idle);
    assert_eq!(world.engine.store().task(waiting).expect("a task").state, "cancelled");
    world.engine.approve(waiting).expect("too late");
    assert_eq!(world.actions().len(), 1);
}

#[test]
fn a_long_action_ends_when_stopped_and_says_what_is_left() {
    let world = World::new();
    world.engine.submit("type the text from the right window into the left one").expect("accepted");
    world.until("started", || world.actions().len() == 1);
    assert_eq!(world.engine.stop_all().expect("stop"), 1);
    world.until("idle", || world.engine.snapshot().expect("a snapshot").phase == Phase::Idle);
    let task = world.engine.store().recent(1).expect("tasks").pop().expect("a task");
    assert_eq!(task.state, "cancelled");
    assert_eq!(task.error.as_deref(), Some("The left window has the first 2 lines."));
}

#[test]
fn a_refused_request_changes_nothing() {
    let world = World::new();
    let long = format!("remind me to {} in 5 minutes", "x".repeat(60_000));
    assert!(world.engine.submit(&long).is_err());
    assert!(world.engine.store().reminders().expect("reminders").is_empty());
}

#[test]
fn a_stop_while_a_request_is_being_understood_wins() {
    let world = World::new();
    world.seen.slow_lookup.store(true, Ordering::SeqCst);
    thread::scope(|scope| {
        let request = scope.spawn(|| world.engine.submit("open Chrome"));
        world.until("looking", || world.seen.looking.load(Ordering::SeqCst));
        world.engine.stop_all().expect("stop");
        world.seen.slow_lookup.store(false, Ordering::SeqCst);
        request.join().expect("no panic").expect("accepted");
    });
    let before = world.engine.stops();
    world.engine.stop_all().expect("stop");
    world.engine.submit_since("open Chrome", before).expect("accepted");
    world.engine.submit_since("remember that I like tea", before).expect("accepted");
    assert!(world.engine.store().recall("", 5).expect("memories").is_empty());
    world.until("idle", || world.engine.snapshot().expect("a snapshot").phase == Phase::Idle);
    assert!(world.actions().is_empty());
}

#[test]
fn a_yes_answers_only_a_question_just_asked() {
    let world = World::new();
    let old = world.say("close Notepad").id;
    world.say("what is 1+1");
    let answer = world.say("sure").answer.expect("an answer");
    assert!(answer.contains("close every Notepad window"), "{answer}");
    assert_eq!(world.engine.store().task(old).expect("a task").state, "awaiting_approval");
    assert!(world.actions().is_empty());
    world.say("no");
    let new = world.say("close Notepad").id;
    world.say("yez"); // Misheard, so the question still stands.
    world.say("yes");
    world.until("closed", || world.engine.store().task(new).expect("a task").state == "succeeded");
}

#[test]
fn a_doubtful_reminder_is_set_only_after_a_yes() {
    let world = World::new();
    let asked = world.say("remind me before my flight at 11:59 pm");
    assert_eq!(asked.state, "awaiting_approval");
    assert!(world.engine.store().reminders().expect("reminders").is_empty());
    world.say("no");
    assert!(world.engine.store().reminders().expect("reminders").is_empty());
    world.say("remind me before my flight at 11:59 pm");
    world.say("yes");
    let reminders = world.engine.store().reminders().expect("reminders");
    assert_eq!(reminders.len(), 1);
    assert_eq!(reminders[0].text, "before my flight");
    assert!(world.actions().is_empty(), "the computer isn't asked to do it");
}

#[test]
fn it_says_what_is_open() {
    let world = World::new();
    let answer = |text: &str| world.say(text).answer.unwrap_or_default();
    let all = answer("what's on my screen?");
    assert_eq!(
        all,
        "These windows are open:\n- Win(https evil.test) - Google Chrome\n- a.txt - Notepad (minimized)"
    );
    assert!(answer("can you see chrome on the screen?").starts_with("Yes, Google Chrome is open:"));
    assert!(answer("क्या क्रोम खुला है").starts_with("Yes, Google Chrome is open:"));
    assert!(answer("is notepad open").starts_with("notepad is open but minimized:"));
    assert_eq!(answer("do I have excel open?"), "No, Excel isn't open.");
    assert!(world.actions().is_empty());
    world.say("is the bank open?");
    assert_eq!(world.actions(), [Action::Search("is the bank open".into())]);
}

#[test]
fn it_asks_what_to_type() {
    let world = World::new();
    let answer = world.say("Can you start typing on my notepad?").answer.expect("an answer");
    assert!(answer.starts_with("What should I type"), "{answer}");
    assert_eq!(world.say("Buy milk and eggs").state, "awaiting_approval");
    world.say("yes");
    let milk = "Buy milk and eggs".into();
    let enter = Action::Enter { text: milk, field: String::new(), app: "notepad".into() };
    assert_eq!(world.actions(), [enter]);
    // Text that sounds like a command is still the text.
    for text in ["hello", "Open house on Sunday", "Close the deal with Ravi", "remember the milk"] {
        world.say("type in notepad");
        let effect = world.say(text).effect.unwrap_or_default();
        assert_eq!(effect, format!("Type \"{text}\" in notepad"));
        world.say("no");
    }
    // A stop ends the question.
    world.say("type in notepad");
    world.engine.stop_all().expect("stopped");
    assert_ne!(world.say("will it rain in Delhi").state, "awaiting_approval");
    // Words that only look like an app do nothing.
    let done = world.actions().len();
    for text in [
        "type 2 diabetes in children", "write good morning in Telugu", "tap water in Hyderabad",
        "scroll the page down", "hindi mein ek kavita likho", "తెలుగులో ఒక కథ రాయి",
        "enter key not working in Excel", "type milk in the search box",
    ] {
        assert_ne!(world.say(text).state, "awaiting_approval", "{text}");
    }
    assert_eq!(world.actions().len(), done);
    assert!(world.say("Can you read notepad").answer.expect("one").contains("side by side"));
}

#[test]
fn pressing_and_typing_wait_for_a_yes() {
    let world = World::new();
    let answer = world.say("what can I press in Google Chrome?").answer.expect("an answer");
    assert!(answer.contains("- Reload") && !answer.contains("]("), "{answer}");
    let asked = world.say("click Reload in Google Chrome");
    assert_eq!(asked.state, "awaiting_approval");
    assert_eq!(asked.effect.as_deref(), Some("Press \"Reload\" in Google Chrome"));
    world.say("no");
    assert_eq!(world.say("type hi in notepad").state, "awaiting_approval");
    assert!(world.actions().is_empty());
    world.say("yes");
    let hi = Action::Enter { text: "hi".into(), field: String::new(), app: "notepad".into() };
    assert_eq!(world.actions(), [hi]);
}

#[test]
fn freer_wording_goes_through_the_same_rules() {
    let world = World::new();
    let suggest = |line: &str| *world.seen.suggestion.lock().expect("one") = line.into();
    suggest("open chrome");
    world.say("get chrome going");
    assert_eq!(world.actions(), [Action::Open("Google Chrome".into())]);
    suggest("close chrome");
    let task = world.say("I'm done browsing in chrome");
    assert_eq!(task.state, "awaiting_approval", "closing still asks");
    world.say("no");
    suggest("open no such app");
    let task = world.say("fetch the thingamajig");
    assert!(task.answer.expect("an answer").contains("don't know how"));
    suggest("delete everything");
    assert!(world.say("clean it all up").answer.expect("an answer").contains("didn't understand"));
    // Nothing private leaves the computer or is kept on a guess.
    suggest("search rash");
    assert_eq!(world.say("I have a rash on my leg").state, "awaiting_approval");
    world.say("no");
    suggest("remember: diabetes");
    assert_eq!(world.say("my doctor says I have diabetes").state, "awaiting_approval");
    world.say("no");
    suggest("check wife");
    world.say("my wife is still in the other room");
    assert!(world.engine.snapshot().expect("one").memories.is_empty());
    assert_eq!(world.actions().len(), 1);
    suggest("remember: car");
    world.say("the car is on level 4, keep it in mind");
    world.say("yes");
    assert_eq!(world.engine.snapshot().expect("one").memories.len(), 1);
    suggest("search biryani");
    world.say("a good biryani recipe would be great");
    world.say("yes");
    let search = Action::Search("a good biryani recipe would be great".into());
    assert_eq!(world.actions()[1..], [search]);
    // A question that would be searched for anyway needs no yes.
    suggest("search penguins");
    assert_eq!(world.say("do penguins fly?").state, "succeeded");
    suggest("broken");
    assert!(world.say("fetch it").answer.expect("an answer").starts_with("The model is damaged."));
    suggest("none");
    assert!(world.say("switch to dark mode").answer.expect("one").contains("don't know how"));
    // Clear requests and plain questions never wait for it.
    let before = world.seen.thought.lock().expect("thoughts").len();
    world.say("open chrome");
    world.say("who won the match?");
    assert_eq!(world.seen.thought.lock().expect("thoughts").len(), before);
}

#[test]
fn a_stop_ends_thinking() {
    let world = World::new();
    *world.seen.suggestion.lock().expect("one") = "open chrome".into();
    world.seen.slow_thinking.store(true, Ordering::SeqCst);
    let engine = Arc::clone(&world.engine);
    let asking = thread::spawn(move || engine.submit("get chrome going").expect("accepted"));
    world.until("thinking", || world.engine.snapshot().expect("one").phase == Phase::Thinking);
    world.engine.stop_all().expect("stopped");
    asking.join().expect("ended");
    assert!(world.actions().is_empty());
    assert_eq!(world.engine.snapshot().expect("one").phase, Phase::Idle);
}
