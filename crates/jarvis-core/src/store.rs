//! Durable state in SQLite: tasks, provider guards, memories, reminders, events.
//!
//! Contract
//! - One process owns the data folder at a time, enforced by a lock file.
//! - Every change is one transaction, so a crash leaves the state before it or
//!   after it, never between.
//! - A task only moves along the edges in [`Store::advance`].
//! - The event log never holds what was asked, answered or remembered.

use std::fs::{self, File, TryLockError};
use std::path::Path;

use rusqlite::{Connection, OptionalExtension, Row, TransactionBehavior, params};
use serde::Serialize;

use crate::intent::{Action, Route};

pub const MAX_PROMPT_CHARS: usize = 50_000;
pub const MAX_UNFINISHED: i64 = 20;
const MAX_MEMORY_CHARS: usize = 2_000;
const MAX_EVENTS: i64 = 10_000;
const APPROVAL_MS: i64 = 10 * MINUTE;

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;
const FAILURE_THRESHOLD: i64 = 3;

const SCHEMA_VERSION: i64 = 1;
const SCHEMA: &str = "
CREATE TABLE tasks (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  prompt TEXT NOT NULL,
  kind TEXT NOT NULL CHECK (kind IN ('local','action','ask','research')),
  route TEXT NOT NULL,
  action TEXT,
  state TEXT NOT NULL CHECK (state IN
    ('queued','awaiting_approval','running','waiting','succeeded','failed','cancelled')),
  answer TEXT,
  source TEXT,
  error TEXT,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  CHECK ((kind = 'action') = (action IS NOT NULL)),
  CHECK ((state = 'succeeded') = (answer IS NOT NULL))
);
CREATE INDEX tasks_state ON tasks(state);
CREATE TABLE providers (
  name TEXT PRIMARY KEY,
  allowed INTEGER NOT NULL DEFAULT 0,
  daily_calls INTEGER NOT NULL DEFAULT 50,
  failures INTEGER NOT NULL DEFAULT 0,
  open_until INTEGER NOT NULL DEFAULT 0,
  probe INTEGER,
  reason TEXT NOT NULL DEFAULT ''
);
INSERT INTO providers (name) VALUES ('claude'), ('codex');
CREATE TABLE calls (
  id INTEGER PRIMARY KEY,
  provider TEXT NOT NULL,
  started_at INTEGER NOT NULL,
  ms INTEGER,
  outcome TEXT
);
CREATE INDEX calls_recent ON calls(provider, started_at);
CREATE VIRTUAL TABLE memories USING fts5(text, created_at UNINDEXED);
CREATE TABLE reminders (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  text TEXT NOT NULL,
  due_at INTEGER NOT NULL,
  fired_at INTEGER
);
CREATE TABLE settings (name TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE events (
  id INTEGER PRIMARY KEY,
  at INTEGER NOT NULL,
  task_id INTEGER,
  kind TEXT NOT NULL,
  detail TEXT NOT NULL
);
";

#[derive(Debug)]
pub enum Error {
    /// An expected refusal, worded for the user.
    Refused(String),
    Data(rusqlite::Error),
    File(std::io::Error),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Refused(message) => f.write_str(message),
            Self::Data(error) => write!(f, "JARVIS could not use its data file: {error}"),
            Self::File(error) => write!(f, "JARVIS could not use its data folder: {error}"),
        }
    }
}
impl std::error::Error for Error {}
impl From<rusqlite::Error> for Error {
    fn from(error: rusqlite::Error) -> Self {
        Self::Data(error)
    }
}
impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Self::File(error)
    }
}
pub type Result<T> = std::result::Result<T, Error>;

fn refuse<T>(message: impl Into<String>) -> Result<T> {
    Err(Error::Refused(message.into()))
}

#[derive(Clone, Debug, PartialEq)]
pub enum Work {
    Act(Action),
    Ask(Route),
    Research(Route),
}

#[derive(Clone, Debug, Serialize)]
pub struct Task {
    pub id: i64,
    pub prompt: String,
    pub kind: String,
    pub state: String,
    pub answer: Option<String>,
    pub source: Option<String>,
    pub error: Option<String>,
    pub created_at: i64,
    /// What an action will do, in words.
    pub effect: Option<String>,
    #[serde(skip)]
    pub work: Option<Work>,
}

#[derive(Clone, Debug)]
pub enum Outcome {
    Succeeded {
        answer: String,
        source: String,
    },
    /// Could work later: nothing was wrong with the request itself.
    Waiting(String),
    Failed(String),
    Cancelled,
}

#[derive(Clone, Debug, Serialize)]
pub struct ProviderState {
    pub name: String,
    pub allowed: bool,
    pub daily_calls: i64,
    pub calls_today: i64,
    pub paused_until: Option<i64>,
    pub reason: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Memory {
    pub id: i64,
    pub text: String,
    pub created_at: i64,
}

#[derive(Clone, Debug, Serialize)]
pub struct Reminder {
    pub id: i64,
    pub text: String,
    pub due_at: i64,
    pub fired_at: Option<i64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Indicators {
    pub finished: i64,
    pub succeeded: i64,
    pub without_ai: i64,
    pub call_p95_ms: Option<i64>,
}

pub type Clock = fn() -> i64;

pub struct Store {
    db: Connection,
    clock: Clock,
    _lock: File,
}

const TASK: &str =
    "SELECT id, prompt, kind, route, action, state, answer, source, error, created_at FROM tasks";

fn read_task(row: &Row<'_>) -> rusqlite::Result<Task> {
    let kind: String = row.get(2)?;
    let route: String = row.get(3)?;
    let route = serde_json::from_str(&route).unwrap_or(Route::Local);
    let action: Option<String> = row.get(4)?;
    let action: Option<Action> = action.and_then(|text| serde_json::from_str(&text).ok());
    Ok(Task {
        id: row.get(0)?,
        prompt: row.get(1)?,
        state: row.get(5)?,
        answer: row.get(6)?,
        source: row.get(7)?,
        error: row.get(8)?,
        created_at: row.get(9)?,
        effect: action.as_ref().map(Action::describe),
        work: match kind.as_str() {
            "ask" => Some(Work::Ask(route)),
            "research" => Some(Work::Research(route)),
            _ => action.map(Work::Act),
        },
        kind,
    })
}

fn json<T: Serialize>(value: &T) -> Result<String> {
    serde_json::to_string(value).map_err(|error| Error::Refused(error.to_string()))
}

/// Words too common to show that a memory is about a question.
const COMMON: &str = " the and for are was were has had have that this these those with from what \
    when where which who whom whose why how does did can could should would will shall may might \
    must you your yours mine our ours they them their its his her hers him she not but all any \
    some about into over under than then there here just like get got make made most more much \
    many one two new out now too very use used using want need know tell give show best good \
    better way thing things say says said been being also only really please explain describe \
    don dont doesn didn isn aren wasn weren won wouldn couldn shouldn hasn haven hadn ain \
    mustn needn first last next time times day days today year years \
    think thought long great right sure still even ever never always because ";

fn memory(row: &Row<'_>) -> rusqlite::Result<Memory> {
    Ok(Memory { id: row.get(0)?, text: row.get(1)?, created_at: row.get(2)? })
}

fn is_telling(word: &str) -> bool {
    word.chars().count() > 2 && !COMMON.contains(&format!(" {} ", word.to_lowercase()))
}

/// Quotes each word, so no input can be read as full-text query syntax.
fn match_any(text: &str, keep: impl Fn(&str) -> bool) -> String {
    let words =
        text.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty() && keep(word));
    words.take(30).map(|word| format!("\"{word}\"")).collect::<Vec<_>>().join(" OR ")
}

fn looks_secret(text: &str) -> bool {
    let lower = text.to_lowercase();
    ["password", "passcode", "passphrase", "api key", "secret key", "private key", "pin is", "cvv"]
        .iter()
        .any(|word| lower.contains(word))
        || text.split_whitespace().any(|word| {
            ["sk-", "ghp_", "github_pat_", "AKIA", "xoxb-"].iter().any(|p| word.starts_with(p))
        })
}

impl Store {
    pub fn open(folder: &Path, clock: Clock) -> Result<Self> {
        fs::create_dir_all(folder)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(folder, fs::Permissions::from_mode(0o700))?;
        }
        let lock = File::create(folder.join("jarvis.lock"))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return refuse("JARVIS is already running."),
            Err(TryLockError::Error(error)) => return Err(error.into()),
        }
        let db = Connection::open(folder.join("jarvis.db"))?;
        db.pragma_update(None, "journal_mode", "WAL")?;
        db.pragma_update(None, "synchronous", "FULL")?;
        db.pragma_update(None, "secure_delete", "ON")?;
        let mut store = Self { db, clock, _lock: lock };
        store.migrate()?;
        store.recover()?;
        Ok(store)
    }

    fn write<T>(&mut self, work: impl FnOnce(&Connection, i64) -> Result<T>) -> Result<T> {
        let now = (self.clock)();
        let transaction = self.db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let value = work(&transaction, now)?;
        transaction.commit()?;
        Ok(value)
    }

    fn migrate(&mut self) -> Result<()> {
        self.write(|db, _| {
            let version: i64 = db.query_row("PRAGMA user_version", [], |row| row.get(0))?;
            if version > SCHEMA_VERSION {
                return refuse("This data was saved by a newer JARVIS. Update JARVIS to open it.");
            }
            if version == 0 {
                db.execute_batch(SCHEMA)?;
                db.pragma_update(None, "user_version", SCHEMA_VERSION)?;
            }
            Ok(())
        })
    }

    /// Settles whatever the last run left unfinished. A question can safely be
    /// asked again, but only when Mohit says so, because it uses allowance. An
    /// action may already have happened, so it is never repeated.
    fn recover(&mut self) -> Result<()> {
        self.write(|db, now| {
            let changed = db.execute(
                "UPDATE tasks SET updated_at = ?1,
                   state = CASE WHEN state = 'awaiting_approval' THEN 'cancelled'
                     WHEN kind = 'action' THEN 'failed' ELSE 'waiting' END,
                   error = CASE WHEN state = 'awaiting_approval' THEN 'JARVIS closed before you answered.'
                     WHEN kind = 'action' THEN
                       'JARVIS closed during this action. Check whether it happened before you ask again.'
                     ELSE 'JARVIS closed before this finished.' END
                 WHERE state IN ('queued','running','awaiting_approval')",
                [now],
            )?;
            db.execute("UPDATE calls SET outcome = 'interrupted' WHERE outcome IS NULL", [])?;
            db.execute(
                "UPDATE providers SET open_until = 0, probe = NULL WHERE probe IS NOT NULL",
                [],
            )?;
            if changed > 0 {
                event(db, now, None, "recovered", &changed.to_string())?;
            }
            Ok(())
        })
    }

    // Tasks

    /// Records a request that is answered already.
    pub fn record(&mut self, prompt: &str, answer: &str) -> Result<i64> {
        check_prompt(prompt)?;
        self.write(|db, now| {
            db.execute(
                "INSERT INTO tasks (prompt, kind, route, state, answer, source, created_at, updated_at)
                 VALUES (?1, 'local', '\"local\"', 'succeeded', ?2, 'JARVIS', ?3, ?3)",
                params![prompt, answer, now],
            )?;
            Ok(db.last_insert_rowid())
        })
    }

    /// Records work to do. An action that needs a yes waits for it.
    pub fn create(&mut self, prompt: &str, work: &Work) -> Result<Task> {
        check_prompt(prompt)?;
        let (kind, route, action) = match work {
            Work::Act(action) => ("action", Route::Local, Some(action)),
            Work::Ask(route) => ("ask", *route, None),
            Work::Research(route) => ("research", *route, None),
        };
        let state = match action {
            Some(action) if action.needs_approval() => "awaiting_approval",
            _ => "queued",
        };
        let route = json(&route)?;
        let action = action.map(json).transpose()?;
        let id = self.write(|db, now| {
            let unfinished: i64 = db.query_row(
                "SELECT count(*) FROM tasks
                 WHERE state IN ('queued','running','waiting','awaiting_approval')",
                [],
                |row| row.get(0),
            )?;
            if unfinished >= MAX_UNFINISHED {
                return refuse(format!(
                    "{unfinished} requests are unfinished. Resume or cancel some first."
                ));
            }
            db.execute(
                "INSERT INTO tasks (prompt, kind, route, action, state, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
                params![prompt, kind, route, action, state, now],
            )?;
            let id = db.last_insert_rowid();
            event(db, now, Some(id), state, kind)?;
            Ok(id)
        })?;
        self.task(id)
    }

    pub fn task(&self, id: i64) -> Result<Task> {
        let task =
            self.db.query_row(&format!("{TASK} WHERE id = ?1"), [id], read_task).optional()?;
        task.ok_or_else(|| Error::Refused("That request no longer exists.".into()))
    }

    /// The most recent tasks, oldest first.
    pub fn recent(&self, limit: i64) -> Result<Vec<Task>> {
        let sql = format!("SELECT * FROM ({TASK} ORDER BY id DESC LIMIT ?1) ORDER BY id");
        let mut statement = self.db.prepare_cached(&sql)?;
        Ok(statement.query_map([limit], read_task)?.collect::<rusqlite::Result<_>>()?)
    }

    pub fn next_queued(&self) -> Result<Option<i64>> {
        let sql = "SELECT min(id) FROM tasks WHERE state = 'queued' AND kind <> 'action'";
        Ok(self.db.query_row(sql, [], |row| row.get(0))?)
    }

    /// Moves a task from `from` to `to`, or returns false if it is not in `from`.
    /// This is what makes an approval, or a start, work only once.
    fn advance(&mut self, id: i64, from: &str, to: &str) -> Result<bool> {
        self.write(|db, now| {
            let moved = db.execute(
                "UPDATE tasks SET state = ?3, error = NULL, updated_at = ?4
                 WHERE id = ?1 AND state = ?2",
                params![id, from, to, now],
            )? == 1;
            if moved {
                event(db, now, Some(id), to, "")?;
            }
            Ok(moved)
        })
    }

    pub fn start(&mut self, id: i64) -> Result<bool> {
        self.advance(id, "queued", "running")
    }

    pub fn resume(&mut self, id: i64) -> Result<bool> {
        self.advance(id, "waiting", "queued")
    }

    /// Accepts the stored action exactly as it was shown. An old request expires.
    pub fn approve(&mut self, id: i64) -> Result<bool> {
        if (self.clock)() - self.task(id)?.created_at > APPROVAL_MS {
            self.cancel_idle(Some(id), "This request expired before you approved it.")?;
            return Ok(false);
        }
        self.advance(id, "awaiting_approval", "running")
    }

    /// Cancels one task, or all, that nothing is running yet.
    pub fn cancel_idle(&mut self, id: Option<i64>, reason: &str) -> Result<usize> {
        self.write(|db, now| {
            let count = db.execute(
                "UPDATE tasks SET state = 'cancelled', error = ?2, updated_at = ?3
                 WHERE state IN ('queued','waiting','awaiting_approval') AND (?1 IS NULL OR id = ?1)",
                params![id, reason, now],
            )?;
            event(db, now, id, "cancelled", &count.to_string())?;
            Ok(count)
        })
    }

    /// Settles a running task.
    pub fn finish(&mut self, id: i64, outcome: &Outcome) -> Result<()> {
        let (state, answer, source, error) = match outcome {
            Outcome::Succeeded { answer, source } => {
                ("succeeded", Some(answer), Some(source), None)
            }
            Outcome::Waiting(reason) => ("waiting", None, None, Some(reason)),
            Outcome::Failed(reason) => ("failed", None, None, Some(reason)),
            Outcome::Cancelled => ("cancelled", None, None, None),
        };
        self.write(|db, now| {
            let moved = db.execute(
                "UPDATE tasks SET state = ?2, answer = ?3, source = ?4, error = ?5, updated_at = ?6
                 WHERE id = ?1 AND state = 'running'",
                params![id, state, answer, source, error, now],
            )?;
            if moved == 1 {
                event(db, now, Some(id), state, "")?;
            }
            Ok(())
        })
    }

    /// Erases finished requests with their text.
    pub fn clear_history(&mut self) -> Result<()> {
        self.write(|db, now| {
            db.execute("DELETE FROM tasks WHERE state IN ('succeeded','failed','cancelled')", [])?;
            event(db, now, None, "history_cleared", "")
        })?;
        self.db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        Ok(())
    }

    // Provider guards: permission, daily limit and circuit breaker

    pub fn providers(&self) -> Result<Vec<ProviderState>> {
        let now = (self.clock)();
        let mut statement = self.db.prepare_cached(
            "SELECT name, allowed, daily_calls, open_until, reason, (SELECT count(*) FROM calls
               WHERE provider = name AND started_at > ?1) FROM providers ORDER BY name",
        )?;
        let rows = statement.query_map([now - DAY], |row| {
            let paused_until: i64 = row.get(3)?;
            Ok(ProviderState {
                name: row.get(0)?,
                allowed: row.get(1)?,
                daily_calls: row.get(2)?,
                paused_until: (paused_until > now).then_some(paused_until),
                reason: row.get(4)?,
                calls_today: row.get(5)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn is_allowed(&self, provider: &str) -> Result<bool> {
        let sql = "SELECT allowed FROM providers WHERE name = ?1";
        Ok(self.db.query_row(sql, [provider], |row| row.get(0)).optional()?.unwrap_or(false))
    }

    /// Changes the permission and limit, and clears any pause.
    pub fn set_provider(&mut self, name: &str, allowed: bool, daily_calls: i64) -> Result<()> {
        if !(1..=1000).contains(&daily_calls) {
            return refuse("The daily limit must be from 1 to 1000.");
        }
        self.write(|db, now| {
            db.execute(
                "UPDATE providers SET allowed = ?2, daily_calls = ?3, failures = 0, open_until = 0,
                   probe = NULL, reason = '' WHERE name = ?1",
                params![name, allowed, daily_calls],
            )?;
            event(db, now, None, "permission", &format!("{name} {allowed}"))
        })
    }

    /// Charges a call to the daily limit before it is made, so a crash can only
    /// over-count. `Err(Refused)` says why the call may not be made.
    pub fn begin_call(&mut self, name: &str, timeout_ms: i64) -> Result<i64> {
        self.write(|db, now| {
            let (allowed, cap, failures, open_until): (bool, i64, i64, i64) = db.query_row(
                "SELECT allowed, daily_calls, failures, open_until FROM providers WHERE name = ?1",
                [name],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )?;
            if !allowed {
                return refuse("not turned on");
            }
            if open_until > now {
                let minutes = (open_until - now + MINUTE - 1) / MINUTE;
                return refuse(format!("paused for {minutes} min after errors or a usage limit"));
            }
            let used: i64 = db.query_row(
                "SELECT count(*) FROM calls WHERE provider = ?1 AND started_at > ?2",
                params![name, now - DAY],
                |row| row.get(0),
            )?;
            if used >= cap {
                return refuse(format!("reached your limit of {cap} calls a day"));
            }
            db.execute(
                "INSERT INTO calls (provider, started_at) VALUES (?1, ?2)",
                params![name, now],
            )?;
            let id = db.last_insert_rowid();
            if failures >= FAILURE_THRESHOLD {
                // Half-open: this call is the only probe until it ends.
                db.execute(
                    "UPDATE providers SET open_until = ?2, probe = ?3 WHERE name = ?1",
                    params![name, now + timeout_ms + MINUTE, id],
                )?;
            }
            Ok(id)
        })
    }

    /// Records how a call ended and moves the circuit breaker.
    pub fn end_call(&mut self, id: i64, name: &str, ms: i64, outcome: &str) -> Result<()> {
        self.write(|db, now| {
            db.execute(
                "UPDATE calls SET ms = ?2, outcome = ?3 WHERE id = ?1",
                params![id, ms, outcome],
            )?;
            let (failures, until, probe, reason): (i64, i64, Option<i64>, String) = db.query_row(
                "SELECT failures, open_until, probe, reason FROM providers WHERE name = ?1",
                [name],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )?;
            // Only the probe may shorten a pause. Any other call started before it.
            let is_probe = probe == Some(id);
            let floor = if is_probe { 0 } else { until };
            let (failures, until, reason) = match outcome {
                "ok" if is_probe || until <= now => (0, 0, String::new()),
                "usage_limit" => {
                    let failures = failures.max(FAILURE_THRESHOLD);
                    (failures, floor.max(now + HOUR), "usage limit reached".into())
                }
                "transient" | "timeout" | "bad_output" => {
                    let failures = (failures + 1).min(20);
                    let doublings = u32::try_from(failures - FAILURE_THRESHOLD).ok();
                    let pause = doublings.map_or(0, |n| now + (MINUTE << n).min(HOUR));
                    if pause > floor {
                        (failures, pause, "repeated errors".into())
                    } else {
                        (failures, floor, reason)
                    }
                }
                // Says nothing about the service.
                _ => (failures, floor, reason),
            };
            let probe = if is_probe { None } else { probe };
            db.execute(
                "UPDATE providers SET failures = ?2, open_until = ?3, probe = ?4, reason = ?5
                 WHERE name = ?1",
                params![name, failures, until, probe, reason],
            )?;
            event(db, now, None, "call", &format!("{name} {outcome} {ms}ms"))
        })
    }

    // Memories, reminders and settings

    pub fn remember(&mut self, text: &str) -> Result<()> {
        if text.chars().count() > MAX_MEMORY_CHARS {
            return refuse(format!("A memory can be up to {MAX_MEMORY_CHARS} characters."));
        }
        if looks_secret(text) {
            return refuse(
                "That looks like a password or key, so I didn't save it. Keep it in a password manager.",
            );
        }
        self.write(|db, now| {
            db.execute("DELETE FROM memories WHERE lower(text) = lower(?1)", [text])?;
            db.execute(
                "INSERT INTO memories (text, created_at) VALUES (?1, ?2)",
                params![text, now],
            )?;
            event(db, now, None, "remembered", "")
        })
    }

    /// Memories about `topic`, best first, or the newest ones for an empty topic.
    /// What the person asked to see: every memory, or those about a topic.
    pub fn recall(&self, topic: &str, limit: i64) -> Result<Vec<Memory>> {
        if !topic.trim().is_empty() {
            return self.search(&match_any(topic, |_| true), limit);
        }
        let sql = "SELECT rowid, text, created_at FROM memories ORDER BY rowid DESC LIMIT ?1";
        let mut statement = self.db.prepare_cached(sql)?;
        Ok(statement.query_map([limit], memory)?.collect::<rusqlite::Result<_>>()?)
    }

    /// Memories to send with a question. Common words alone never select one.
    pub fn relevant(&self, question: &str, limit: i64) -> Result<Vec<Memory>> {
        self.search(&match_any(question, is_telling), limit)
    }

    fn search(&self, query: &str, limit: i64) -> Result<Vec<Memory>> {
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let mut statement = self.db.prepare_cached(
            "SELECT rowid, text, created_at FROM memories WHERE memories MATCH ?1
             ORDER BY rank LIMIT ?2",
        )?;
        Ok(statement.query_map(params![query, limit], memory)?.collect::<rusqlite::Result<_>>()?)
    }

    pub fn forget(&mut self, id: i64) -> Result<()> {
        self.write(|db, now| {
            db.execute("DELETE FROM memories WHERE rowid = ?1", [id])?;
            event(db, now, None, "forgotten", "")
        })
    }

    pub fn remind(&mut self, text: &str, due_at: i64) -> Result<()> {
        self.write(|db, now| {
            db.execute(
                "INSERT INTO reminders (text, due_at) VALUES (?1, ?2)",
                params![text, due_at],
            )?;
            event(db, now, None, "reminder_set", "")
        })
    }

    pub fn reminders(&self) -> Result<Vec<Reminder>> {
        let mut statement = self
            .db
            .prepare_cached("SELECT id, text, due_at, fired_at FROM reminders ORDER BY due_at")?;
        let rows = statement.query_map([], read_reminder)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Takes the reminders that are due. Each is marked before it is announced,
    /// so a crash can't announce it twice; it stays listed until dismissed.
    pub fn take_due(&mut self) -> Result<Vec<Reminder>> {
        self.write(|db, now| {
            let mut statement = db.prepare(
                "UPDATE reminders SET fired_at = ?1 WHERE fired_at IS NULL AND due_at <= ?1
                 RETURNING id, text, due_at, fired_at",
            )?;
            let rows = statement.query_map([now], read_reminder)?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
    }

    pub fn delete_reminder(&mut self, id: i64) -> Result<()> {
        self.write(|db, _| {
            db.execute("DELETE FROM reminders WHERE id = ?1", [id])?;
            Ok(())
        })
    }

    pub fn setting(&self, name: &str) -> Result<Option<String>> {
        let sql = "SELECT value FROM settings WHERE name = ?1";
        Ok(self.db.query_row(sql, [name], |row| row.get(0)).optional()?)
    }

    pub fn set_setting(&mut self, name: &str, value: &str) -> Result<()> {
        self.write(|db, _| {
            db.execute(
                "INSERT INTO settings VALUES (?1, ?2) ON CONFLICT DO UPDATE SET value = ?2",
                [name, value],
            )?;
            Ok(())
        })
    }

    /// Measured service levels over the last 7 days.
    pub fn indicators(&self) -> Result<Indicators> {
        let since = (self.clock)() - 7 * DAY;
        let (finished, succeeded, without_ai) = self.db.query_row(
            "SELECT count(*), coalesce(sum(state = 'succeeded'), 0),
               coalesce(sum(kind IN ('local','action')), 0)
             FROM tasks WHERE state IN ('succeeded','failed') AND created_at > ?1",
            [since],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
        let call_p95_ms = self
            .db
            .query_row(
                "SELECT ms FROM calls WHERE outcome = 'ok' AND started_at > ?1 ORDER BY ms DESC
                 LIMIT 1 OFFSET (SELECT count(*) / 20 FROM calls
                   WHERE outcome = 'ok' AND started_at > ?1)",
                [since],
                |row| row.get(0),
            )
            .optional()?;
        Ok(Indicators { finished, succeeded, without_ai, call_p95_ms })
    }
}

fn read_reminder(row: &Row<'_>) -> rusqlite::Result<Reminder> {
    Ok(Reminder { id: row.get(0)?, text: row.get(1)?, due_at: row.get(2)?, fired_at: row.get(3)? })
}

pub fn check_prompt(prompt: &str) -> Result<()> {
    if prompt.trim().is_empty() {
        return refuse("There is nothing to do in an empty request.");
    }
    if prompt.chars().count() > MAX_PROMPT_CHARS {
        return refuse(format!("A request can be up to {MAX_PROMPT_CHARS} characters."));
    }
    Ok(())
}

fn event(db: &Connection, now: i64, task: Option<i64>, kind: &str, detail: &str) -> Result<()> {
    db.execute(
        "INSERT INTO events (at, task_id, kind, detail) VALUES (?1, ?2, ?3, ?4)",
        params![now, task, kind, detail],
    )?;
    db.execute("DELETE FROM events WHERE id <= ?1", [db.last_insert_rowid() - MAX_EVENTS])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use proptest::prelude::*;
    use tempfile::TempDir;

    use super::*;

    thread_local!(static NOW: Cell<i64> = const { Cell::new(1_000 * DAY) });
    fn clock() -> i64 {
        NOW.get()
    }
    fn wait(ms: i64) {
        NOW.set(NOW.get() + ms);
    }
    fn open() -> (Store, TempDir) {
        let folder = TempDir::new().expect("a folder");
        (Store::open(folder.path(), clock).expect("a store"), folder)
    }
    fn close_action() -> Work {
        Work::Act(Action::Close("Notepad".into()))
    }

    #[test]
    fn only_one_process_may_open_the_folder() {
        let (store, folder) = open();
        assert!(matches!(Store::open(folder.path(), clock), Err(Error::Refused(_))));
        drop(store);
        assert!(Store::open(folder.path(), clock).is_ok());
    }

    #[test]
    fn recovery_repeats_questions_but_never_actions() {
        let (mut store, folder) = open();
        let question = store.create("why?", &Work::Ask(Route::Automatic)).expect("a task").id;
        let action = store.create("close", &close_action()).expect("a task").id;
        let unanswered = store.create("close", &close_action()).expect("a task").id;
        assert!(store.start(question).expect("start"));
        assert!(store.approve(action).expect("approve"));
        store.set_provider("claude", true, 5).expect("allow");
        store.begin_call("claude", 1_000).expect("a call");
        drop(store);
        let store = Store::open(folder.path(), clock).expect("a store");
        assert_eq!(store.task(question).expect("a task").state, "waiting");
        assert_eq!(store.task(action).expect("a task").state, "failed");
        assert_eq!(store.task(unanswered).expect("a task").state, "cancelled");
        assert_eq!(store.providers().expect("providers")[0].calls_today, 1);
    }

    #[test]
    fn an_approval_works_once_and_expires() {
        let (mut store, _folder) = open();
        let id = store.create("close", &close_action()).expect("a task").id;
        assert!(!store.start(id).expect("start"), "it must not start without a yes");
        assert!(store.approve(id).expect("approve"));
        assert!(!store.approve(id).expect("approve"));
        let old = store.create("close", &close_action()).expect("a task").id;
        wait(APPROVAL_MS + 1);
        assert!(!store.approve(old).expect("approve"));
        assert_eq!(store.task(old).expect("a task").state, "cancelled");
    }

    #[test]
    fn a_late_result_cannot_replace_a_settled_one() {
        let (mut store, _folder) = open();
        let id = store.create("why?", &Work::Ask(Route::Automatic)).expect("a task").id;
        store.start(id).expect("start");
        store.finish(id, &Outcome::Cancelled).expect("finish");
        let late = Outcome::Succeeded { answer: "late".into(), source: "claude".into() };
        store.finish(id, &late).expect("finish");
        assert_eq!(store.task(id).expect("a task").state, "cancelled");
    }

    #[test]
    fn unfinished_work_is_bounded() {
        let (mut store, _folder) = open();
        for _ in 0..MAX_UNFINISHED {
            store.create("why?", &Work::Ask(Route::Automatic)).expect("a task");
        }
        assert!(store.create("why?", &Work::Ask(Route::Automatic)).is_err());
        store.cancel_idle(None, "").expect("cancel");
        assert!(store.create("why?", &Work::Ask(Route::Automatic)).is_ok());
    }

    #[test]
    fn calls_need_permission_and_stay_under_the_limit() {
        let (mut store, _folder) = open();
        assert!(store.begin_call("claude", 1).is_err());
        store.set_provider("claude", true, 2).expect("allow");
        for _ in 0..2 {
            let call = store.begin_call("claude", 1).expect("a call");
            store.end_call(call, "claude", 5, "ok").expect("end");
        }
        assert!(store.begin_call("claude", 1).is_err());
        wait(DAY + 1);
        assert!(store.begin_call("claude", 1).is_ok());
        assert!(store.set_provider("claude", true, 0).is_err());
    }

    #[test]
    fn the_breaker_opens_probes_once_and_closes() {
        let (mut store, _folder) = open();
        store.set_provider("codex", true, 100).expect("allow");
        for _ in 0..3 {
            let call = store.begin_call("codex", 1_000).expect("a call");
            store.end_call(call, "codex", 5, "transient").expect("end");
        }
        assert!(store.begin_call("codex", 1_000).is_err());
        wait(MINUTE + 1);
        let probe = store.begin_call("codex", 1_000).expect("one probe");
        assert!(store.begin_call("codex", 1_000).is_err(), "a second probe must wait");
        store.end_call(probe, "codex", 5, "timeout").expect("end");
        wait(MINUTE + 1);
        assert!(store.begin_call("codex", 1_000).is_err(), "the pause must grow");
        wait(MINUTE);
        let probe = store.begin_call("codex", 1_000).expect("a probe");
        store.end_call(probe, "codex", 5, "ok").expect("end");
        assert!(store.begin_call("codex", 1_000).is_ok());
        assert!(store.begin_call("codex", 1_000).is_ok());
    }

    #[test]
    fn a_usage_limit_pauses_at_once() {
        let (mut store, _folder) = open();
        store.set_provider("claude", true, 100).expect("allow");
        let call = store.begin_call("claude", 1_000).expect("a call");
        store.end_call(call, "claude", 5, "usage_limit").expect("end");
        wait(HOUR - 1);
        assert!(store.begin_call("claude", 1_000).is_err());
        wait(2);
        assert!(store.begin_call("claude", 1_000).is_ok());
    }

    #[test]
    fn an_overlapping_call_cannot_shorten_a_usage_pause() {
        for late in ["ok", "stopped", "transient"] {
            let (mut store, _folder) = open();
            store.set_provider("claude", true, 100).expect("allow");
            let first = store.begin_call("claude", 1_000).expect("a call");
            let second = store.begin_call("claude", 1_000).expect("a call");
            store.end_call(first, "claude", 5, "usage_limit").expect("end");
            store.end_call(second, "claude", 5, late).expect("end");
            wait(HOUR - 1);
            assert!(store.begin_call("claude", 1_000).is_err(), "{late}");
        }
    }

    #[test]
    fn a_crash_or_stop_during_a_probe_allows_another() {
        let (mut store, folder) = open();
        store.set_provider("claude", true, 100).expect("allow");
        let call = store.begin_call("claude", 1_000).expect("a call");
        store.end_call(call, "claude", 5, "usage_limit").expect("end");
        wait(HOUR);
        let probe = store.begin_call("claude", 1_000).expect("a probe");
        store.end_call(probe, "claude", 5, "stopped").expect("end");
        store.begin_call("claude", 1_000).expect("another probe");
        drop(store);
        let mut store = Store::open(folder.path(), clock).expect("a store");
        assert!(store.begin_call("claude", 1_000).is_ok());
    }

    #[test]
    fn a_common_word_does_not_match_a_memory() {
        let (mut store, _folder) = open();
        store.remember("the clinic said my test was positive").expect("saved");
        assert!(store.relevant("what was the capital of France", 5).expect("found").is_empty());
        store.remember("I don't want my parents to know I lost my job").expect("saved");
        assert!(store.relevant("Why don't magnets stick to wood?", 5).expect("found").is_empty());
        assert_eq!(store.relevant("which clinic was it?", 5).expect("found").len(), 1);
        store.remember("I work at Acme").expect("saved");
        assert_eq!(store.relevant("where do I work?", 5).expect("found").len(), 1);
        store.remember("Today is my birthday").expect("saved");
        assert_eq!(store.recall("today", 5).expect("found").len(), 1);
    }

    #[test]
    fn memories_are_found_deduplicated_and_never_secrets() {
        let (mut store, _folder) = open();
        store.remember("I prefer Java").expect("saved");
        store.remember("i prefer java").expect("saved");
        store.remember("My sister lives in Pune").expect("saved");
        let found = store.relevant("which language, Java or Go?", 5).expect("found");
        assert_eq!(found.len(), 1);
        store.forget(found[0].id).expect("forgotten");
        assert!(store.recall("java", 5).expect("found").is_empty());
        assert_eq!(store.recall("", 5).expect("found").len(), 1);
        assert!(store.remember("my password is hunter2").is_err());
    }

    #[test]
    fn a_reminder_fires_once() {
        let (mut store, _folder) = open();
        store.remind("stretch", clock() + MINUTE).expect("set");
        assert!(store.take_due().expect("due").is_empty());
        wait(MINUTE);
        assert_eq!(store.take_due().expect("due").len(), 1);
        assert!(store.take_due().expect("due").is_empty());
        assert_eq!(store.reminders().expect("list").len(), 1);
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]
        #[test]
        fn no_text_breaks_storage_or_search(text in "\\PC{1,60}") {
            let (mut store, _folder) = open();
            let _ = store.remember(&text);
            prop_assert!(store.recall(&text, 5).is_ok());
            if !text.trim().is_empty() {
                prop_assert!(store.record(&text, "ok").is_ok());
            }
        }
    }
}
