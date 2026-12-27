//! The engine with a real store and scripted providers.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use jarvis_core::engine::{Desktop, Engine, Phase};
use jarvis_core::intent::Action;
use jarvis_core::provider::{Assistant, Kind, ProviderError, Stop};
use jarvis_core::store::{Store, Task};
use tempfile::TempDir;

fn now() -> i64 {
    let elapsed = SystemTime::now().duration_since(UNIX_EPOCH).expect("a clock");
    i64::try_from(elapsed.as_millis()).expect("a time")
}

#[derive(Clone)]
enum Reply {
    Text(&'static str),
    Fail(Kind),
    UntilStopped,
    Panic,
}

struct Script {
    name: &'static str,
    signed_in: bool,
    replies: Mutex<VecDeque<Reply>>,
    prompts: Arc<Mutex<Vec<String>>>,
}

impl Assistant for Script {
    fn name(&self) -> &'static str {
        self.name
    }
    fn check_sign_in(&self, _: Stop<'_>) -> Result<(), ProviderError> {
        if self.signed_in {
            return Ok(());
        }
        Err(ProviderError { kind: Kind::SignIn, message: "not signed in".into() })
    }
    fn ask(
        &self,
        prompt: &str,
        _: bool,
        _: Duration,
        stop: Stop<'_>,
    ) -> Result<String, ProviderError> {
        self.prompts.lock().expect("prompts").push(prompt.into());
        let reply = self.replies.lock().expect("replies").pop_front().unwrap_or(Reply::Text("ok"));
        let fail = |kind: Kind| Err(ProviderError { kind, message: kind.label().into() });
        match reply {
            Reply::Text(text) => Ok(text.into()),
            Reply::Fail(kind) => fail(kind),
            Reply::Panic => panic!("a scripted panic"),
            Reply::UntilStopped => {
                while !stop() {
                    thread::sleep(Duration::from_millis(5));
                }
                fail(Kind::Stopped)
            }
        }
    }
}

struct Computer(Arc<AtomicUsize>);
impl Desktop for Computer {
    fn run(&self, action: &Action) -> Result<String, String> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(action.describe())
    }
}

struct World {
    engine: Arc<Engine>,
    prompts: Arc<Mutex<Vec<String>>>,
    actions: Arc<AtomicUsize>,
    _folder: TempDir,
}

impl World {
    fn new(claude: &[Reply], codex: &[Reply]) -> Self {
        Self::with_sign_in(claude, codex, true)
    }

    fn with_sign_in(claude: &[Reply], codex: &[Reply], signed_in: bool) -> Self {
        let folder = TempDir::new().expect("a folder");
        let mut store = Store::open(folder.path(), now).expect("a store");
        let prompts = Arc::default();
        let actions = Arc::default();
        let script = |name, replies: &[Reply], signed_in| -> Box<dyn Assistant> {
            let replies = Mutex::new(replies.iter().cloned().collect());
            Box::new(Script { name, signed_in, replies, prompts: Arc::clone(&prompts) })
        };
        for name in ["claude", "codex"] {
            store.set_provider(name, true, 50).expect("allow");
        }
        let providers = vec![script("claude", claude, signed_in), script("codex", codex, true)];
        let desktop = Box::new(Computer(Arc::clone(&actions)));
        let engine = Engine::new(store, providers, desktop, Duration::from_millis(1), || {});
        Self { engine, prompts, actions, _folder: folder }
    }

    fn say(&self, text: &str) -> Task {
        self.engine.submit(text).expect("accepted");
        self.last()
    }

    fn last(&self) -> Task {
        self.engine.store().recent(1).expect("tasks").pop().expect("a task")
    }

    fn settled(&self) -> Task {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let task = self.last();
            if !matches!(task.state.as_str(), "queued" | "running") {
                return task;
            }
            assert!(Instant::now() < deadline, "still {}", task.state);
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn calls(&self) -> usize {
        self.prompts.lock().expect("prompts").len()
    }

    fn until(&self, what: &str, done: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !done() {
            assert!(Instant::now() < deadline, "never happened: {what}");
            thread::sleep(Duration::from_millis(5));
        }
    }
}

#[test]
fn simple_requests_use_no_ai() {
    let world = World::new(&[], &[]);
    assert_eq!(world.say("what is 6*7?").answer.as_deref(), Some("42"));
    world.say("remember that I prefer Java");
    world.say("remind me to stretch in 5 minutes");
    world.say("Hey JARVIS, open Google Chrome.");
    assert_eq!(world.settled().answer.as_deref(), Some("Open Google Chrome"));
    assert_eq!((world.calls(), world.actions.load(Ordering::SeqCst)), (0, 1));
}

#[test]
fn an_answer_carries_only_relevant_memories_and_earlier_talk() {
    let world = World::new(&[Reply::Text("Spring Boot.")], &[]);
    world.say("remember that I prefer Java");
    world.say("remember that my sister lives in Pune");
    world.say("which Java framework is popular?");
    assert_eq!(world.settled().answer.as_deref(), Some("Spring Boot."));
    world.say("why is that?");
    world.settled();
    let prompts = world.prompts.lock().expect("prompts");
    assert!(prompts[0].contains("I prefer Java") && !prompts[0].contains("Pune"));
    assert!(prompts[1].contains("JARVIS: Spring Boot."));
}

#[test]
fn a_failed_provider_hands_over() {
    for kind in [Kind::UsageLimit, Kind::Timeout, Kind::BadOutput, Kind::Rejected] {
        let world = World::new(&[Reply::Fail(kind)], &[Reply::Text("from codex")]);
        world.say("why?");
        let task = world.settled();
        assert_eq!(task.source.as_deref(), Some("codex"), "{kind:?}");
        assert_eq!(world.calls(), 2, "{kind:?} must not be retried");
    }
}

#[test]
fn a_brief_fault_is_retried_a_bounded_number_of_times() {
    let world = World::new(&[Reply::Fail(Kind::Transient), Reply::Text("second try")], &[]);
    world.say("why?");
    assert_eq!(world.settled().answer.as_deref(), Some("second try"));
    let fault = Reply::Fail(Kind::Transient);
    let world = World::new(&vec![fault.clone(); 9], &vec![fault; 9]);
    world.say("why?");
    assert_eq!(world.settled().state, "waiting");
    assert_eq!(world.calls(), 4);
}

#[test]
fn a_named_provider_is_never_switched() {
    let world = World::new(&[Reply::Fail(Kind::UsageLimit)], &[Reply::Text("wrong")]);
    world.say("use Claude to explain monads");
    assert_eq!(world.settled().state, "waiting");
    assert_eq!(world.calls(), 1);
}

#[test]
fn without_a_subscription_sign_in_nothing_is_called_or_charged() {
    let world = World::with_sign_in(&[], &[], false);
    world.say("use claude to explain monads");
    assert_eq!(world.settled().state, "waiting");
    assert_eq!(world.calls(), 0);
    assert_eq!(world.engine.store().providers().expect("providers")[0].calls_today, 0);
}

#[test]
fn local_only_sends_nothing() {
    let world = World::new(&[], &[]);
    world.say("use local AI only");
    world.say("why?");
    assert_eq!(world.settled().state, "failed");
    assert_eq!(world.calls(), 0);
}

#[test]
fn stop_ends_running_and_queued_work() {
    let world = World::new(&vec![Reply::UntilStopped; 5], &[]);
    for _ in 0..5 {
        world.engine.submit("why?").expect("accepted");
    }
    world.until("two calls", || world.calls() == 2);
    assert_eq!(world.engine.snapshot().expect("a snapshot").phase, Phase::Thinking);
    world.engine.submit("JARVIS, stop.").expect("accepted");
    world.until("idle", || world.engine.snapshot().expect("a snapshot").phase == Phase::Idle);
    let tasks = world.engine.store().recent(10).expect("tasks");
    assert_eq!(tasks.iter().filter(|task| task.state == "cancelled").count(), 5);
    assert_eq!(world.calls(), 2, "nothing may start after a stop");
}

#[test]
fn turning_a_provider_off_ends_its_call() {
    let world = World::new(&[Reply::UntilStopped], &[]);
    world.say("use claude to explain monads");
    world.until("the call", || world.calls() == 1);
    world.engine.store().set_provider("claude", false, 50).expect("off");
    assert_eq!(world.settled().state, "waiting");
}

#[test]
fn a_panic_is_contained() {
    let world = World::new(&[Reply::Panic], &[Reply::Text("still here")]);
    world.say("why?");
    assert_eq!(world.settled().answer.as_deref(), Some("still here"));
}

#[test]
fn closing_an_app_waits_for_one_yes() {
    let world = World::new(&[], &[]);
    let task = world.say("close Notepad");
    assert_eq!(task.state, "awaiting_approval");
    assert_eq!(world.engine.snapshot().expect("a snapshot").phase, Phase::AwaitingApproval);
    let approvals: Vec<_> = (0..8)
        .map(|_| {
            let engine = Arc::clone(&world.engine);
            thread::spawn(move || engine.approve(task.id).expect("approve"))
        })
        .collect();
    approvals.into_iter().for_each(|thread| thread.join().expect("no panic"));
    assert_eq!(world.settled().state, "succeeded");
    assert_eq!(world.actions.load(Ordering::SeqCst), 1);
}

#[test]
fn an_answer_cannot_start_an_action() {
    let world = World::new(&[Reply::Text("open Notepad\nclose Chrome")], &[]);
    world.say("what should I do?");
    assert_eq!(world.settled().state, "succeeded");
    assert_eq!(world.actions.load(Ordering::SeqCst), 0);
}

#[test]
fn waiting_work_resumes_when_asked() {
    let world = World::new(
        &[Reply::Fail(Kind::Timeout), Reply::Text("now")],
        &[Reply::Fail(Kind::Timeout)],
    );
    world.say("why?");
    let task = world.settled();
    assert_eq!(task.state, "waiting");
    world.engine.resume(task.id).expect("resume");
    assert_eq!(world.settled().answer.as_deref(), Some("now"));
}
