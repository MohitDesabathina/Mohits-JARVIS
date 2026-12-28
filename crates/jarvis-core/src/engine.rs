//! Decides what each request needs, runs it, and settles it durably.
//!
//! A language model on this computer may suggest what freer wording means. It sees only
//! what the person said, and its suggestion goes through the same rules as any request.

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use jiff::Zoned;
use serde::Serialize;

use crate::intent::{Action, HELP, Intent, from_command, local_time, may_be_a_request, parse};
use crate::store::{Indicators, Memory, Outcome, Reminder, Result, Store, Task, check_prompt};

/// The computer. Contract: `run` performs the action at most once, returns what
/// it observed afterwards, and says so when it could not confirm the result. `stop`
/// turns true when the person stops it. Only an action long enough to notice looks at
/// it, and then says what was left half done.
pub trait Desktop: Send + Sync {
    fn run(&self, action: &Action, stop: &AtomicBool) -> std::result::Result<String, String>;

    /// The windows a person can see, front to back, of one app or of all.
    fn open_windows(&self, app: Option<&str>) -> std::result::Result<Vec<OpenWindow>, String>;

    /// The names of the buttons and fields in an app's window, written by that app.
    fn controls(&self, app: &str) -> std::result::Result<Vec<String>, String>;

    /// The proper name of the one installed app that a spoken or misspelled name
    /// means, if there is exactly one.
    fn app_called(&self, name: &str) -> Option<String>;
}

/// Turns freer wording into one command, or `None` if it can't. An error is
/// worded for the person. `stopped` ends it early.
pub trait Interpreter: Send + Sync {
    fn command(
        &self,
        text: &str,
        stopped: &dyn Fn() -> bool,
    ) -> std::result::Result<Option<String>, String>;
}

/// How long the next request counts as the text to type.
const ANSWER_WITHIN: Duration = Duration::from_secs(120);
/// Requests that may wait for the interpreter at once.
const MOST_THINKING: usize = 3;

#[derive(Clone, Debug)]
pub struct OpenWindow {
    /// Written by the app or a web page, so it is only ever shown.
    pub title: String,
    pub is_minimized: bool,
}

/// How many windows an answer lists.
const LISTED: usize = 12;

/// A title as plain text: an answer is shown as Markdown, and a title mustn't add links.
pub fn plain_title(title: &str) -> String {
    let title = title.replace("://", " ").replace("www.", "www ");
    let kept = title.chars().filter(|c| !c.is_control() && !"[]<>`*_|\\~#".contains(*c));
    let short: String = kept.take(80).collect();
    short.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn list(windows: &[OpenWindow]) -> String {
    let line = |window: &OpenWindow| {
        let note = if window.is_minimized { " (minimized)" } else { "" };
        format!("\n- {}{note}", plain_title(&window.title))
    };
    let mut lines: String = windows.iter().take(LISTED).map(line).collect();
    if windows.len() > LISTED {
        lines += &format!("\n- and {} more", windows.len() - LISTED);
    }
    lines
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Idle,
    /// Working out what freer wording means.
    Thinking,
    Executing,
    AwaitingApproval,
}

/// How well JARVIS understands some words. It picks between languages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Understood {
    No,
    /// Something to look up, or an app that isn't installed.
    Partly,
    Yes,
}

#[derive(Serialize)]
pub struct Snapshot {
    pub phase: Phase,
    pub owner: String,
    pub tasks: Vec<Task>,
    pub memories: Vec<Memory>,
    pub reminders: Vec<Reminder>,
    pub indicators: Indicators,
}

type Running = HashMap<i64, Arc<AtomicBool>>;

pub struct Engine {
    store: Mutex<Store>,
    running: Mutex<Running>,
    desktop: Box<dyn Desktop>,
    interpreter: Box<dyn Interpreter>,
    thinking: AtomicUsize,
    changed: Box<dyn Fn() + Send + Sync>,
    /// Requests in a row that made no sense.
    misses: AtomicUsize,
    /// Emergency stops so far. A request begun before one never starts an action.
    stops: AtomicU64,
    /// The app that JARVIS just asked "what should I type?" about, with the count of stops
    /// and the time then.
    typing_in: Mutex<Option<(String, u64, Instant)>>,
}

/// A panic elsewhere can't leave these half-changed: each holds one value that
/// is replaced whole, or a database that rolls back.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn in_a_sentence(effect: &str) -> String {
    let mut letters = effect.chars();
    letters.next().map(|first| first.to_lowercase().chain(letters).collect()).unwrap_or_default()
}

fn one_or_many(waiting: &[i64]) -> String {
    if waiting.is_empty() {
        "Nothing is waiting for your answer.".into()
    } else {
        "More than one thing is waiting. Please choose with the buttons.".into()
    }
}

impl Engine {
    pub fn new(
        store: Store,
        desktop: Box<dyn Desktop>,
        interpreter: Box<dyn Interpreter>,
        changed: impl Fn() + Send + Sync + 'static,
    ) -> Arc<Self> {
        Arc::new(Self {
            store: Mutex::new(store),
            running: Mutex::default(),
            desktop,
            interpreter,
            thinking: AtomicUsize::new(0),
            changed: Box::new(changed),
            misses: AtomicUsize::new(0),
            stops: AtomicU64::new(0),
            typing_in: Mutex::default(),
        })
    }

    /// Direct access for simple reads and edits. Do not hold it across a call
    /// back into the engine.
    pub fn store(&self) -> MutexGuard<'_, Store> {
        lock(&self.store)
    }

    pub fn snapshot(&self) -> Result<Snapshot> {
        let store = self.store();
        let phase = if !store.awaiting()?.is_empty() {
            Phase::AwaitingApproval
        } else if !lock(&self.running).is_empty() {
            Phase::Executing
        } else if self.thinking.load(Ordering::SeqCst) > 0 {
            Phase::Thinking
        } else {
            Phase::Idle
        };
        Ok(Snapshot {
            phase,
            owner: store.setting("owner")?.unwrap_or_else(|| "Mohit".into()),
            tasks: store.recent(100)?,
            memories: store.recall("", 200)?,
            reminders: store.reminders()?,
            indicators: store.indicators()?,
        })
    }

    /// Whether an action is under way.
    pub fn is_acting(&self) -> bool {
        !lock(&self.running).is_empty()
    }

    pub fn understands(&self, text: &str) -> Understood {
        match parse(text, &Zoned::now()) {
            Intent::Unknown(_) => Understood::No,
            Intent::Act(Action::Search(_)) => Understood::Partly,
            Intent::Act(Action::Open(name) | Action::Close(name) | Action::Show(name))
            | Intent::Look { app: Some(name), .. }
                if self.desktop.app_called(&name).is_none() =>
            {
                Understood::Partly
            }
            _ => Understood::Yes,
        }
    }

    /// Handles one request. Returns once it is answered or safely started.
    pub fn submit(self: &Arc<Self>, text: &str) -> Result<()> {
        self.submit_since(text, self.stops())
    }

    /// The count to give [`Self::submit_since`].
    pub fn stops(&self) -> u64 {
        self.stops.load(Ordering::SeqCst)
    }

    /// Like [`Self::submit`], for a request that began when `stops` was read, such as
    /// a spoken one. A stop since then wins.
    pub fn submit_since(self: &Arc<Self>, text: &str, stops: u64) -> Result<()> {
        check_prompt(text)?;
        let intent = parse(text, &Zoned::now());
        let typing_in = lock(&self.typing_in).take();
        let intent = match (typing_in, intent) {
            // The answer to "what should I type?", even if it sounds like a command: "Close
            // the deal with Ravi". It is shown before it is typed.
            (Some((app, before, asked)), intent)
                if before == stops
                    && asked.elapsed() < ANSWER_WITHIN
                    && !matches!(intent, Intent::Stop | Intent::No | Intent::Yes) =>
            {
                Intent::Act(Action::Enter { text: text.trim().into(), field: String::new(), app })
            }
            (_, intent) => self.interpret(text, intent, stops),
        };
        let result = self.dispatch(text, intent, stops);
        (self.changed)();
        result
    }

    /// Whether a name means something on this computer.
    fn is_known(&self, name: &str) -> bool {
        self.desktop.app_called(name).is_some()
            || self.desktop.open_windows(Some(name)).is_ok_and(|windows| !windows.is_empty())
    }

    /// Asks the interpreter about words that the fixed patterns didn't settle.
    fn interpret(&self, text: &str, intent: Intent, stops: u64) -> Intent {
        let intent = match intent {
            // "Switch to dark mode" isn't about an app, nor is "write hello in Telugu".
            Intent::Act(Action::Show(name))
            | Intent::Read { app: name, .. }
            | Intent::TypeWhat { app: name }
            | Intent::Controls { app: name }
            | Intent::Act(
                Action::Press { app: name, .. }
                | Action::Enter { app: name, .. }
                | Action::Replace { app: name, .. }
                | Action::Scroll { app: name, .. },
            ) if !self.is_known(&name) => Intent::Unknown(text.trim().into()),
            other => other,
        };
        if !matches!(intent, Intent::Unknown(_)) && !may_be_a_request(text, &intent) {
            return intent;
        }
        let is_too_many = self.thinking.fetch_add(1, Ordering::SeqCst) >= MOST_THINKING;
        (self.changed)();
        let work = AssertUnwindSafe(|| -> std::result::Result<_, String> {
            let line = self.interpreter.command(text, &|| self.stops() != stops)?;
            let found = line.and_then(|line| from_command(&line, text, &Zoned::now()));
            // A made-up app is worse than a question.
            Ok(found.filter(|intent| match intent {
                Intent::Act(
                    Action::Open(name)
                    | Action::Show(name)
                    | Action::Close(name)
                    | Action::Press { app: name, .. }
                    | Action::Enter { app: name, .. }
                    | Action::Scroll { app: name, .. },
                )
                | Intent::Look { app: Some(name), .. } => self.is_known(name),
                _ => true,
            }))
        });
        let suggested = if is_too_many {
            Ok(None)
        } else {
            catch_unwind(work).unwrap_or_else(|_| Err("I couldn't think that through.".into()))
        };
        self.thinking.fetch_sub(1, Ordering::SeqCst);
        match suggested {
            // "Will it rain?" is searched for anyway, so the same idea from the model is no
            // reason to ask.
            Ok(Some(Intent::Act(Action::Suggested(found))))
                if matches!(*found, Action::Search(_))
                    && matches!(intent, Intent::Act(Action::Search(_))) =>
            {
                intent
            }
            Ok(Some(suggestion)) => suggestion,
            Err(reason) if matches!(intent, Intent::Unknown(_)) => {
                Intent::Say(format!("{reason}\n\n{HELP}"))
            }
            Ok(None) | Err(_) => intent,
        }
    }

    fn dispatch(self: &Arc<Self>, text: &str, intent: Intent, stops: u64) -> Result<()> {
        let misses = match intent {
            Intent::Unknown(_) => self.misses.fetch_add(1, Ordering::Relaxed),
            _ => self.misses.swap(0, Ordering::Relaxed),
        };
        if self.stops() != stops && !matches!(intent, Intent::Stop | Intent::No) {
            return self.store().record(text, "You stopped this.").map(drop);
        }
        let answer = match intent {
            Intent::Stop => {
                let count = self.stop_all()?;
                if count == 0 { "Nothing was running.".into() } else { "Stopped.".into() }
            }
            Intent::Say(answer) => answer,
            Intent::Remember(fact) => {
                self.store().remember(&fact)?;
                format!("I'll remember: {fact}")
            }
            Intent::Recall(topic) => {
                let found = self.store().recall(&topic, 20)?;
                if found.is_empty() {
                    "I have nothing saved about that.".into()
                } else {
                    let lines: Vec<_> = found.iter().map(|m| format!("- {}", m.text)).collect();
                    lines.join("\n")
                }
            }
            Intent::Remind { text, at } => {
                let due = at.timestamp().as_millisecond();
                self.remind(&text, due)?
            }
            Intent::TypeWhat { app } => {
                let app = self.desktop.app_called(&app).unwrap_or(app);
                let answer = format!("What should I type in {app}? Say or type just the text.");
                *lock(&self.typing_in) = Some((app, stops, Instant::now()));
                answer
            }
            Intent::Read { app, .. } => {
                let app = self.desktop.app_called(&app).unwrap_or(app);
                match self.desktop.open_windows(Some(&app)) {
                    Ok(windows) if windows.is_empty() => {
                        format!("{app} isn't open. Say \"open {app}\" first.")
                    }
                    Ok(_) => format!(
                        "I can read {app} to type its text into Notepad or Notepad++. Put {app} \
                         and an empty Notepad side by side. Then say \"type the text from the \
                         right window into the left one\", or the other way around."
                    ),
                    Err(reason) => reason,
                }
            }
            Intent::Controls { app } => {
                let app = self.desktop.app_called(&app).unwrap_or(app);
                match self.desktop.controls(&app) {
                    Ok(names) if names.is_empty() => {
                        format!("I can't see any buttons or fields with a name in {app}.")
                    }
                    Ok(names) => {
                        let names: Vec<_> = names.iter().map(|name| plain_title(name)).collect();
                        format!("In {app} I can see:\n- {}", names.join("\n- "))
                    }
                    Err(reason) => reason,
                }
            }
            Intent::Look { app: None, .. } => match self.desktop.open_windows(None) {
                Ok(windows) if windows.is_empty() => "No other windows are open.".into(),
                Ok(windows) => format!("These windows are open:{}", list(&windows)),
                Err(reason) => reason,
            },
            Intent::Look { app: Some(name), question } => {
                let proper = self.desktop.app_called(&name);
                let shown = proper.clone().unwrap_or(name);
                match self.desktop.open_windows(Some(&shown)) {
                    // "Is the bank open?" isn't about this computer.
                    Ok(windows) if windows.is_empty() && proper.is_none() => {
                        return self.start(text, Action::Search(question), stops);
                    }
                    Ok(windows) if windows.is_empty() => format!("No, {shown} isn't open."),
                    Ok(windows) if windows.iter().all(|window| window.is_minimized) => {
                        format!("{shown} is open but minimized:{}", list(&windows))
                    }
                    Ok(windows) => format!("Yes, {shown} is open:{}", list(&windows)),
                    Err(reason) => reason,
                }
            }
            Intent::Yes => {
                let waiting = self.store().awaiting()?;
                if let [id] = waiting[..] {
                    if !self.just_asked(id, misses)? {
                        let effect = self.store().task(id)?.effect.unwrap_or_default();
                        let answer = format!(
                            "I asked that a while ago. To {}, press its Yes button or tell me again.",
                            in_a_sentence(&effect)
                        );
                        self.store().record(text, &answer)?;
                        return Ok(());
                    }
                    if self.stops() != stops {
                        return Ok(());
                    }
                    self.store().record(text, "OK.")?;
                    return self.approve(id);
                }
                one_or_many(&waiting)
            }
            Intent::No => {
                let waiting = self.store().awaiting()?;
                if let [id] = waiting[..] {
                    self.store().record(text, "OK, I won't.")?;
                    return self.stop(id);
                }
                if waiting.is_empty() { "OK, I won't.".into() } else { one_or_many(&waiting) }
            }
            Intent::Unknown(heard) => {
                if misses == 0 {
                    format!("I don't know how to do \"{heard}\" yet. Can you say it another way?")
                } else {
                    format!("I still didn't understand \"{heard}\". {HELP}")
                }
            }
            Intent::Act(action) => return self.start(text, self.with_app_name(action), stops),
        };
        self.store().record(text, &answer)?;
        Ok(())
    }

    fn remind(&self, text: &str, due: i64) -> Result<String> {
        self.store().remind(text, due)?;
        Ok(format!("I'll remind you {}: {text}", local_time(due)))
    }

    /// Whether nothing but misheard requests came after a question. A "yes" to anything
    /// older may be about something else.
    fn just_asked(&self, id: i64, misses: usize) -> Result<bool> {
        let since = i64::try_from(misses).unwrap_or(i64::MAX).saturating_add(1);
        Ok(self.store().recent(since)?.first().is_some_and(|task| task.id == id))
    }

    /// Puts the app's proper name in the action, so a question about closing it, and
    /// the record of it, say what will really happen.
    fn with_app_name(&self, action: Action) -> Action {
        let proper = |name: String| self.desktop.app_called(&name).unwrap_or(name);
        match action {
            Action::Open(name) => Action::Open(proper(name)),
            Action::Close(name) => Action::Close(proper(name)),
            Action::Show(name) => Action::Show(proper(name)),
            Action::Press { control, app } => Action::Press { control, app: proper(app) },
            Action::Enter { text, field, app } => Action::Enter { text, field, app: proper(app) },
            Action::Replace { text, field, app } => {
                Action::Replace { text, field, app: proper(app) }
            }
            Action::Scroll { app, down } => Action::Scroll { app: proper(app), down },
            other => other,
        }
    }

    fn start(self: &Arc<Self>, prompt: &str, action: Action, stops: u64) -> Result<()> {
        let started = {
            let mut store = self.store();
            // A later stop needs the store too, and will find this action registered.
            if self.stops() != stops {
                return store.record(prompt, "You stopped this.").map(drop);
            }
            let id = store.create(prompt, &action)?.id;
            self.begin(&mut store, id, Store::start)?
        };
        if let Some(started) = started {
            self.spawn(started);
        }
        Ok(())
    }

    /// Marks a task `running` and registers it, both under the store lock that
    /// the caller holds. So a stop, which takes the same lock, sees a task as
    /// either idle or registered and can never miss it.
    fn begin(
        &self,
        store: &mut Store,
        id: i64,
        advance: impl FnOnce(&mut Store, i64) -> Result<bool>,
    ) -> Result<Option<(Task, Arc<AtomicBool>)>> {
        let task = store.task(id)?;
        if !advance(store, id)? {
            return Ok(None);
        }
        let stop = Arc::new(AtomicBool::new(false));
        lock(&self.running).insert(id, Arc::clone(&stop));
        Ok(Some((task, stop)))
    }

    /// Runs a task that [`Self::begin`] started.
    fn spawn(self: &Arc<Self>, (task, stop): (Task, Arc<AtomicBool>)) {
        let engine = Arc::clone(self);
        let id = task.id;
        let started = thread::Builder::new().name(format!("task-{id}")).spawn(move || {
            let work = AssertUnwindSafe(|| engine.execute(&task, &stop));
            let outcome = catch_unwind(work).unwrap_or_else(|_| {
                Outcome::Failed("JARVIS hit an internal error on this request.".into())
            });
            engine.settle(id, &outcome);
        });
        if let Err(error) = started {
            self.settle(id, &Outcome::Failed(format!("It couldn't start: {error}")));
        }
    }

    fn settle(self: &Arc<Self>, id: i64, outcome: &Outcome) {
        // If this write fails, the task stays `running` and is recovered at the
        // next start. There is nobody to return the error to here.
        if let Err(error) = self.store().finish(id, outcome) {
            eprintln!("task {id} could not be saved: {error}");
        }
        lock(&self.running).remove(&id);
        (self.changed)();
    }

    fn execute(&self, task: &Task, stop: &AtomicBool) -> Outcome {
        let Some(action) = &task.action else {
            return Outcome::Failed("This request was saved in a form I can't read.".into());
        };
        if stop.load(Ordering::Relaxed) {
            return Outcome::Cancelled(None);
        }
        let action = if let Action::Suggested(action) = action { action } else { action };
        let kept = match action {
            Action::Remind { text, at } => Some(self.remind(text, *at)),
            Action::Remember(fact) => {
                let saved = self.store().remember(fact);
                Some(saved.map(|_| format!("I'll remember: {fact}")))
            }
            _ => None,
        };
        if let Some(kept) = kept {
            return kept.map_or_else(|e| Outcome::Failed(e.to_string()), Outcome::Succeeded);
        }
        match self.desktop.run(action, stop) {
            Ok(seen) => Outcome::Succeeded(seen),
            Err(reason) if stop.load(Ordering::Relaxed) => Outcome::Cancelled(Some(reason)),
            Err(reason) => Outcome::Failed(reason),
        }
    }

    pub fn approve(self: &Arc<Self>, id: i64) -> Result<()> {
        let started = self.begin(&mut self.store(), id, Store::approve)?;
        if let Some(started) = started {
            self.spawn(started);
        }
        (self.changed)();
        Ok(())
    }

    /// Stops one request. A short action already under way finishes, because
    /// half an action is worse than a whole one. Typing out a long text ends early.
    pub fn stop(&self, id: i64) -> Result<()> {
        {
            let mut store = self.store();
            if let Some(stop) = lock(&self.running).get(&id) {
                stop.store(true, Ordering::Relaxed);
            }
            store.cancel_idle(Some(id), "You cancelled this.")?;
        }
        (self.changed)();
        Ok(())
    }

    /// The emergency stop. Returns how many requests it stopped.
    pub fn stop_all(&self) -> Result<usize> {
        let signal = || {
            let running = lock(&self.running);
            running.values().for_each(|stop| stop.store(true, Ordering::Relaxed));
            running.len()
        };
        self.stops.fetch_add(1, Ordering::SeqCst);
        let thinking = self.thinking.load(Ordering::SeqCst);
        signal(); // At once, and even if the store is busy or its disk fails.
        let stopped = {
            // Nothing can start while this holds the store, so nothing is missed.
            let mut store = self.store();
            thinking + signal() + store.cancel_idle(None, "You stopped everything.")?
        };
        (self.changed)();
        Ok(stopped)
    }
}
