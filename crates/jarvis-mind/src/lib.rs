//! A small language model that runs on this computer and turns freer wording into one of
//! JARVIS's own commands. It never acts and never answers: it returns one line in the
//! closed language of `grammar.gbnf`, which `jarvis_core::intent::from_command` reads.
//!
//! The model is Gemma 4 E2B by Google (Apache 2.0), compressed by Unsloth.

mod online;

use std::fs;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, TryLockError};
use std::thread;
use std::time::{Duration, Instant};

use jarvis_download::{Download, Held, Source, sha256, told};
use llama_cpp_2::context::LlamaContext;
use llama_cpp_2::context::params::LlamaContextParams;
use llama_cpp_2::llama_backend::LlamaBackend;
use llama_cpp_2::llama_batch::LlamaBatch;
use llama_cpp_2::model::LlamaModel;
use llama_cpp_2::model::params::LlamaModelParams;
use llama_cpp_2::sampling::LlamaSampler;
use llama_cpp_2::token::LlamaToken;
pub use online::{Online, State};

const MODEL: Download = Download {
    source: Source::DockerHub(
        "ai/gemma4/blobs/sha256:e531007218dfab990486a5de7676a6932d6ea8dea233d1f698d7c21cf8a16889",
    ),
    held: Held {
        name: "gemma-4-e2b-qat.gguf",
        size: 2_620_370_976,
        sha256: "e531007218dfab990486a5de7676a6932d6ea8dea233d1f698d7c21cf8a16889",
    },
};
/// Written after the check, so a half-finished download never counts as installed.
const MARK: &str = "mind.ready";
const PROMPT: &str = include_str!("prompt.txt");
const GRAMMAR: &str = include_str!("grammar.gbnf");
/// Room for the prompt, a request and a command.
const CONTEXT: u32 = 2048;
/// In tokens, longer than any request this is meant for. More would only be slower.
const LONGEST: usize = 120;
/// Tokens read between two looks at the clock and at Stop.
const PIECE: usize = 32;
/// Holds how many times in a row the model was opened without proving that it works. The
/// library can end the whole app on a damaged file, and this is what remembers it.
const TRYING: &str = "mind.trying";
const MOST_TRIES: usize = 3;
const STATE: &str = "mind.state";
const MOST_TOKENS: usize = 64;
/// The most that one request may take, waiting for another included. Opening the model comes on
/// top: 2 to 3 seconds, or about 20 when its prepared state is missing or damaged.
const LIMIT: Duration = Duration::from_secs(12);
/// How long the model stays in memory after its last use.
const REST: Duration = Duration::from_secs(5 * 60);

type Backend = Result<LlamaBackend, String>;

fn backend() -> Result<&'static LlamaBackend, String> {
    static BACKEND: OnceLock<Backend> = OnceLock::new();
    let backend = BACKEND.get_or_init(|| {
        let mut backend = LlamaBackend::init().map_err(broken)?;
        backend.void_logs(); // They would hold what was asked.
        Ok(backend)
    });
    backend.as_ref().map_err(Clone::clone)
}

fn broken(error: impl std::fmt::Display) -> String {
    format!("The language model can't be used: {error}")
}

struct Loaded {
    model: LlamaModel,
    /// The prompt as tokens. Its state after them is kept in memory, so each request only
    /// costs its own words.
    prompt: Vec<LlamaToken>,
    state: PathBuf,
    used: Instant,
}

pub struct Mind {
    folder: PathBuf,
    loaded: Mutex<Option<Loaded>>,
    installing: Mutex<()>,
}

/// The value, unless another thread holds it. A panic leaves a model that is only read, or
/// none, so either is still good.
fn try_lock<T>(mutex: &Mutex<T>) -> Option<MutexGuard<'_, T>> {
    match mutex.try_lock() {
        Ok(guard) => Some(guard),
        Err(TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    }
}

const DAMAGED: &str = "The language model is damaged. Please download it again.";

/// The library is built for processors with these, so on any other it would crash.
fn fits_this_processor() -> bool {
    #[cfg(target_arch = "x86_64")]
    return is_x86_feature_detected!("avx2")
        && is_x86_feature_detected!("fma")
        && is_x86_feature_detected!("f16c")
        && is_x86_feature_detected!("bmi2");
    #[cfg(not(target_arch = "x86_64"))]
    true
}

fn threads() -> i32 {
    // Half, because two threads share a core. More than six stops helping.
    let all = thread::available_parallelism().map_or(4, usize::from);
    i32::try_from((all / 2).clamp(2, 6)).unwrap_or(4)
}

impl Mind {
    pub fn new(folder: PathBuf) -> Self {
        Self { folder, loaded: Mutex::default(), installing: Mutex::default() }
    }

    pub fn is_installed(&self) -> bool {
        self.folder.join(MARK).is_file() && MODEL.held.has_its_size(&self.folder)
    }

    /// What is left to download. 0 if it is ready, or can't run on this processor.
    pub fn megabytes(&self) -> u64 {
        if self.is_installed() || !fits_this_processor() { 0 } else { MODEL.held.size / 1_000_000 }
    }

    /// `progress` gets a percentage when it changes. Setting `stop` ends the download.
    pub fn install(&self, stop: &AtomicBool, progress: impl Fn(u8)) -> Result<(), String> {
        let Some(_only) = try_lock(&self.installing) else {
            return Err("The language model is already downloading.".into());
        };
        fs::create_dir_all(&self.folder).map_err(told)?;
        let shown = AtomicU8::new(u8::MAX);
        MODEL.install(&self.folder, stop, |done| {
            let percent = u8::try_from(done * 100 / MODEL.held.size).unwrap_or(100);
            if shown.swap(percent, Ordering::Relaxed) != percent {
                progress(percent);
            }
        })?;
        let _ = fs::remove_file(self.folder.join(TRYING)); // It counts for the file before.
        fs::write(self.folder.join(MARK), "").map_err(told)
    }

    /// The command that `text` most likely means, or `None` if the model isn't installed
    /// or `stopped` turned true. The first request also loads the model.
    pub fn command(
        &self,
        text: &str,
        stopped: &dyn Fn() -> bool,
    ) -> Result<Option<String>, String> {
        if !self.is_installed() || !fits_this_processor() {
            return Ok(None);
        }
        let start = Instant::now();
        // One at a time: each uses every core.
        let mut loaded = loop {
            if stopped() || start.elapsed() > LIMIT {
                return Ok(None);
            }
            if let Some(loaded) = try_lock(&self.loaded) {
                break loaded;
            }
            thread::sleep(Duration::from_millis(20));
        };
        // Around every request, because some words reach parts of the file that others don't.
        // Without a note on a full disk, a model that has already worked may go on.
        self.prove_intact().or_else(|why| if loaded.is_some() { Ok(()) } else { Err(why) })?;
        let command = if loaded.is_some() {
            answer(&mut loaded, text, start, stopped)
        } else {
            Loaded::new(&self.folder, stopped).and_then(|mind| {
                *loaded = mind;
                answer(&mut loaded, text, Instant::now(), stopped)
            })
        };
        // The app is still here, so whatever came of it, the library didn't end it.
        let _ = fs::remove_file(self.folder.join(TRYING)); // At worst, it is checked again.
        command
    }

    /// Notes that the model is about to be used. If the last time never came to an end, the
    /// app may have ended there, so it checks the whole file first.
    fn prove_intact(&self) -> Result<(), String> {
        let note = self.folder.join(TRYING);
        let tries = fs::read(&note).map_or(0, |tries| tries.len());
        if tries > 0 {
            let _ = fs::remove_file(self.folder.join(STATE)); // It is made again.
            if !MODEL.held.is_intact(&self.folder) {
                let _ = fs::remove_file(self.folder.join(MODEL.held.name));
                return Err(DAMAGED.into());
            }
        }
        if tries >= MOST_TRIES {
            let _ = fs::remove_file(self.folder.join(MARK)); // Then Settings offers it again.
            return Err("The language model keeps failing on this computer, so I stopped using \
                it. Settings can set it up again."
                .into());
        }
        fs::write(&note, vec![b'.'; tries + 1]).map_err(broken)
    }

    /// Whether it holds its memory already. Busy counts too.
    pub fn is_loaded(&self) -> bool {
        try_lock(&self.loaded).is_none_or(|loaded| loaded.is_some())
    }

    /// Frees the memory if the model wasn't used for a while. Call it now and then.
    pub fn rest(&self) {
        // Busy means in use.
        if let Some(mut loaded) = try_lock(&self.loaded)
            && loaded.as_ref().is_some_and(|mind| mind.used.elapsed() > REST)
        {
            *loaded = None;
        }
    }
}

impl Loaded {
    /// `None` if it was stopped.
    fn new(folder: &Path, stopped: &dyn Fn() -> bool) -> Result<Option<Self>, String> {
        let path = folder.join(MODEL.held.name);
        let model = LlamaModel::load_from_file(backend()?, &path, &LlamaModelParams::default());
        let model = model.map_err(|error| {
            if MODEL.held.is_intact(folder) {
                return broken(error);
            }
            let _ = fs::remove_file(&path); // Then it is offered for download again.
            DAMAGED.into()
        })?;
        let system = format!("<|turn>system\n{PROMPT}<turn|>\n<|turn>user\n");
        let prompt = model.vocab().tokenize(system.as_bytes(), true, true);
        let mind = Self { model, prompt, state: folder.join(STATE), used: Instant::now() };
        // The state from an earlier version, or a damaged one, is made again.
        let is_ready = mind.has_whole_state() && {
            let mut context = mind.context()?;
            mind.recall(&mut context)
        };
        Ok((is_ready || mind.study(stopped)?).then_some(mind))
    }

    /// The library ends the app on a cut-off state, so its SHA-256 is kept beside it.
    fn has_whole_state(&self) -> bool {
        let noted = fs::read_to_string(self.state.with_extension("sha256"));
        noted.is_ok_and(|noted| sha256(&self.state).is_ok_and(|hash| hash == noted))
    }

    fn context(&self) -> Result<LlamaContext<'_>, String> {
        let params = LlamaContextParams::default()
            .with_n_ctx(NonZeroU32::new(CONTEXT))
            .with_n_batch(CONTEXT)
            .with_n_threads(threads())
            .with_n_threads_batch(threads());
        self.model.new_context(backend()?, params).map_err(broken)
    }

    /// Puts the state after the prompt into a new context.
    fn recall(&self, context: &mut LlamaContext<'_>) -> bool {
        let read = context.state_seq_load_file(&self.state, 0, CONTEXT as usize);
        read.is_ok_and(|(tokens, _)| tokens == self.prompt)
    }

    /// Reads the prompt, which takes some seconds, and saves the state after it. False if it
    /// was stopped.
    fn study(&self, stopped: &dyn Fn() -> bool) -> Result<bool, String> {
        let mut context = self.context()?;
        let mut batch = LlamaBatch::new(CONTEXT as usize, 1);
        if !read(&mut context, &mut batch, &self.prompt, 0, stopped)? {
            return Ok(false);
        }
        let sum = self.state.with_extension("sha256");
        let _ = fs::remove_file(&sum); // A new state never goes with an old sum.
        context.state_seq_save_file(&self.state, 0, &self.prompt).map_err(broken)?;
        fs::write(sum, sha256(&self.state).map_err(broken)?).map_err(broken)?;
        Ok(true)
    }

    fn command(&self, text: &str, stopped: &dyn Fn() -> bool) -> Result<Option<String>, String> {
        let mut context = self.context()?;
        if !self.recall(&mut context) {
            return Err(broken("its prepared state can't be read"));
        }
        let vocabulary = self.model.vocab();
        // The person's words are never read as the model's own control marks.
        let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut tokens = vocabulary.tokenize(words.as_bytes(), false, false);
        if tokens.len() > LONGEST {
            return Ok(None);
        }
        tokens.extend(vocabulary.tokenize(b"<turn|>\n<|turn>model\n", false, true));
        let mut position = i32::try_from(self.prompt.len()).map_err(broken)?;
        let mut batch = LlamaBatch::new(CONTEXT as usize, 1);
        if !read(&mut context, &mut batch, &tokens, position, stopped)? {
            return Ok(None);
        }
        position += i32::try_from(tokens.len()).map_err(broken)?;
        let grammar = LlamaSampler::grammar(&self.model, GRAMMAR, "root").map_err(broken)?;
        // Always the likeliest token, so the same words always give the same command.
        let mut sampler = LlamaSampler::chain_simple([grammar, LlamaSampler::greedy()]);
        let mut bytes = Vec::new();
        for _ in 0..MOST_TOKENS {
            if stopped() {
                return Ok(None);
            }
            let token = sampler.sample(&context, -1);
            if vocabulary.is_eog(token) {
                break;
            }
            bytes.extend(vocabulary.token_to_piece(token, false, None));
            if bytes.contains(&b'\n') {
                break;
            }
            batch.clear();
            batch.add(token, position, &[0], true).map_err(broken)?;
            position += 1;
            context.decode(&mut batch).map_err(broken)?;
        }
        let line = String::from_utf8_lossy(&bytes);
        Ok(line.lines().next().map(|line| line.trim().to_string()).filter(|line| !line.is_empty()))
    }
}

/// `None` if there is no model, because opening it was stopped.
fn answer(
    loaded: &mut Option<Loaded>,
    text: &str,
    start: Instant,
    stopped: &dyn Fn() -> bool,
) -> Result<Option<String>, String> {
    let Some(mind) = loaded else { return Ok(None) };
    let command = mind.command(text, &|| stopped() || start.elapsed() > LIMIT);
    mind.used = Instant::now();
    command
}

/// Reads tokens into the context, from `position` on. False if it was stopped.
fn read(
    context: &mut LlamaContext<'_>,
    batch: &mut LlamaBatch<'_>,
    tokens: &[LlamaToken],
    mut position: i32,
    stopped: &dyn Fn() -> bool,
) -> Result<bool, String> {
    let pieces = tokens.chunks(PIECE).count();
    for (index, piece) in tokens.chunks(PIECE).enumerate() {
        if stopped() {
            return Ok(false);
        }
        batch.clear();
        for (nth, token) in piece.iter().enumerate() {
            // Only the very last one is asked what comes next.
            let is_last = index + 1 == pieces && nth + 1 == piece.len();
            batch.add(*token, position, &[0], is_last).map_err(broken)?;
            position += 1;
        }
        context.decode(batch).map_err(broken)?;
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_a_model_it_says_nothing() {
        let folder = tempfile::tempdir().expect("a folder");
        let mind = Mind::new(folder.path().into());
        assert!(!mind.is_installed());
        assert_eq!(mind.command("is notepad there", &|| false), Ok(None));
        mind.rest();
        // The right mark without the file.
        fs::write(folder.path().join(MARK), "").expect("written");
        assert!(!mind.is_installed());
    }

    #[test]
    fn a_damaged_model_is_reported_and_removed() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join(MODEL.held.name);
        let file = fs::File::create(&path).expect("made");
        file.set_len(MODEL.held.size).expect("sized"); // Takes no real space.
        fs::write(folder.path().join(MARK), "").expect("written");
        let mind = Mind::new(folder.path().into());
        assert!(mind.is_installed());
        if fits_this_processor() {
            let told = mind.command("hello there", &|| false);
            assert!(told.is_err_and(|error| error.contains("damaged")));
            assert!(!path.exists());
        }
    }

    #[test]
    fn a_model_that_ended_the_app_is_checked_before_the_next_try() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join(MODEL.held.name);
        fs::File::create(&path).expect("made").set_len(MODEL.held.size).expect("sized");
        let mind = Mind::new(folder.path().into());
        assert_eq!(mind.prove_intact(), Ok(()), "the first try needs no slow check");
        assert_eq!(mind.prove_intact(), Err(DAMAGED.into()));
        assert!(!path.exists());
    }

    /// Needs the real model: `JARVIS_MIND=FOLDER cargo test --release -p jarvis-mind --
    /// --ignored`.
    #[test]
    #[ignore = "needs the 2.6 GB model"]
    fn a_damaged_state_is_made_again() {
        let folder = PathBuf::from(std::env::var("JARVIS_MIND").expect("a folder"));
        let ask = || {
            Mind::new(folder.clone())
                .command("fire up the calculator", &|| false)
                .map(|line| line.map(|line| line.to_lowercase()))
        };
        assert_eq!(ask(), Ok(Some("open calculator".into())));
        let state = folder.join(STATE);
        let whole = fs::read(&state).expect("a state");
        for length in [whole.len() / 2, whole.len() - 10, 0] {
            fs::write(&state, &whole[..length]).expect("cut");
            assert_eq!(ask(), Ok(Some("open calculator".into())));
        }
        assert!(!folder.join(TRYING).exists());
        let start = Instant::now();
        let long = "ꙮ༒ⵣ".repeat(60);
        let _ = Mind::new(folder.clone()).command(&long, &|| false).expect("no failure");
        assert!(start.elapsed() < LIMIT + Duration::from_secs(4));
    }
}
