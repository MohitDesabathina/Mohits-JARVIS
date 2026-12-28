//! Turns speech into text on this computer. Sound is held in memory only while a
//! request is spoken, and is never saved or sent anywhere.

mod endpoint;
mod microphone;
mod model;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use endpoint::{Endpoint, Turn};
use sherpa_onnx::{OfflineRecognizer, VoiceActivityDetector};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    English,
    Hindi,
    Telugu,
}

impl Language {
    pub const ALL: [Self; 3] = [Self::English, Self::Hindi, Self::Telugu];

    /// The nearest of the three. Whisper often takes short Hindi or Telugu for one of
    /// their neighbours.
    fn from_code(code: &str) -> Self {
        match code {
            "hi" | "ur" | "pa" | "ne" | "mr" | "bn" | "gu" | "sa" | "sd" => Self::Hindi,
            "te" | "kn" | "ta" | "ml" => Self::Telugu,
            _ => Self::English,
        }
    }
}

/// What the models expect.
const RATE: u32 = 16_000;
/// The speech detector's fixed frame: 32 ms.
const FRAME: usize = 512;
const SILENT_MICROPHONE: Duration = Duration::from_secs(3);
/// How often to notice a stop while no sound arrives.
const CHECK: Duration = Duration::from_millis(200);

const LISTENING: u8 = 0;
const FINISHED: u8 = 1;
const CANCELLED: u8 = 2;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Progress {
    /// The microphone is on. The level is 0 to 1.
    Listening(f32),
    /// The microphone is off and the words are being worked out.
    Transcribing,
}

pub struct Voice {
    folder: PathBuf,
    signal: Mutex<Option<Arc<AtomicU8>>>,
    /// Cancellations so far, so one that comes before the microphone opens still counts.
    cancels: AtomicU64,
    /// One model of each language loads at a time, however often Talk is pressed.
    loading: [Arc<Mutex<()>>; 3],
    installing: Mutex<()>,
}

type Loading = (Language, JoinHandle<Result<OfflineRecognizer, String>>);

/// A request to listen, made before the work begins.
#[derive(Clone, Copy)]
pub struct Ticket(u64);

/// Frees the microphone for the next request however this one ends.
struct Session<'a>(&'a Voice, Arc<AtomicU8>);

impl Drop for Session<'_> {
    fn drop(&mut self) {
        self.1.store(CANCELLED, Ordering::SeqCst); // Models still waiting to load needn't.
        *self.0.signal() = None;
    }
}

impl Voice {
    pub fn new(folder: PathBuf) -> Self {
        Self {
            folder,
            signal: Mutex::default(),
            cancels: AtomicU64::new(0),
            loading: Default::default(),
            installing: Mutex::default(),
        }
    }

    pub fn is_installed(&self, language: Language) -> bool {
        model::is_installed(&self.folder, language)
    }

    fn missing(&self, languages: &[Language]) -> Vec<Language> {
        languages.iter().copied().filter(|language| !self.is_installed(*language)).collect()
    }

    /// What is left to download for these languages.
    pub fn megabytes(&self, languages: &[Language]) -> u64 {
        self.missing(languages).into_iter().map(model::megabytes).sum()
    }

    /// Downloads what is missing. `progress` gets a percentage when it changes. Setting
    /// `stop` ends it.
    pub fn install(
        &self,
        languages: &[Language],
        stop: &AtomicBool,
        progress: impl Fn(u8),
    ) -> Result<(), String> {
        let Ok(_only) = self.installing.try_lock() else {
            return Err("The speech models are already downloading.".into());
        };
        let total = self.megabytes(languages).max(1) * 1_000_000;
        let shown = AtomicU8::new(u8::MAX);
        let mut before = 0;
        for language in self.missing(languages) {
            model::install(&self.folder, language, stop, |done| {
                let percent = u8::try_from((before + done) * 100 / total).unwrap_or(100).min(100);
                if shown.swap(percent, Ordering::Relaxed) != percent {
                    progress(percent);
                }
            })?;
            before += model::megabytes(language) * 1_000_000;
        }
        Ok(())
    }

    pub fn ticket(&self) -> Ticket {
        Ticket(self.cancels.load(Ordering::SeqCst))
    }

    /// Records one request and returns its words, or `None` if nobody spoke or it was
    /// cancelled. It ends by itself after a pause. `score` says how well some words
    /// make sense, from 0 to 2, and settles which language was spoken.
    pub fn listen(
        &self,
        ticket: Ticket,
        languages: &[Language],
        progress: impl Fn(Progress),
        score: impl Fn(&str) -> u8,
    ) -> Result<Option<String>, String> {
        if languages.is_empty() || !self.missing(languages).is_empty() {
            return Err("Download the speech models first.".into());
        }
        let Some(session) = self.begin(ticket)? else { return Ok(None) };
        // Loading while the person talks hides the wait, and dropping the models
        // afterwards leaves no memory in use between requests.
        let models = self.load(languages, &session.1);
        let Some(speech) = self.record(&session.1, &progress)? else { return Ok(None) };
        progress(Progress::Transcribing);
        let text = self.choose(&speech, models, score);
        if session.1.load(Ordering::SeqCst) == CANCELLED {
            return Ok(None);
        }
        text
    }

    /// The words in a recording at 16 kHz. See [`Self::listen`].
    pub fn transcribe(
        &self,
        speech: &[f32],
        languages: &[Language],
        score: impl Fn(&str) -> u8,
    ) -> Result<Option<String>, String> {
        let signal = Arc::new(AtomicU8::new(LISTENING));
        self.choose(speech, self.load(languages, &signal), score)
    }

    fn load(&self, languages: &[Language], signal: &Arc<AtomicU8>) -> Vec<Loading> {
        let load = |language: Language| {
            let (folder, signal) = (self.folder.clone(), Arc::clone(signal));
            let turn = Arc::clone(&self.loading[language as usize]);
            let work = move || {
                let _turn = turn.lock().unwrap_or_else(PoisonError::into_inner);
                if signal.load(Ordering::SeqCst) == CANCELLED {
                    return Err("Cancelled.".into());
                }
                model::recognizer(&folder, language)
            };
            (language, thread::spawn(work))
        };
        languages.iter().copied().map(load).collect()
    }

    fn choose(
        &self,
        speech: &[f32],
        models: Vec<Loading>,
        score: impl Fn(&str) -> u8,
    ) -> Result<Option<String>, String> {
        let mut heard = Vec::new();
        for (language, model) in models {
            let model = model.join().map_err(|_| "The speech model stopped working.")??;
            let text = transcribe(&model, speech);
            if !text.is_empty() {
                heard.push((language, score(&text), text));
            }
        }
        // A command that makes sense in one language settles it. English comes last,
        // because its model turns some Hindi into fluent, wrong English.
        heard.sort_by_key(|(language, ..)| *language == Language::English);
        if let Some(index) = heard.iter().position(|(_, score, _)| *score >= 2) {
            return Ok(Some(heard.swap_remove(index).2));
        }
        if heard.len() > 1
            && let Some(spoken) = self.identify(speech)
            && let Some(index) = heard.iter().position(|(language, ..)| *language == spoken)
        {
            return Ok(Some(heard.swap_remove(index).2));
        }
        Ok(heard.into_iter().next().map(|(.., text)| text))
    }

    fn identify(&self, speech: &[f32]) -> Option<Language> {
        let identifier = model::identifier(&self.folder)?;
        let stream = identifier.create_stream();
        stream.accept_waveform(RATE as i32, speech);
        identifier.compute(&stream).map(|found| Language::from_code(&found.lang))
    }

    /// Ends the recording now and uses what was said.
    pub fn finish(&self) {
        if let Some(signal) = self.signal().as_ref() {
            // A cancelled request stays cancelled.
            let _ =
                signal.compare_exchange(LISTENING, FINISHED, Ordering::SeqCst, Ordering::SeqCst);
        }
    }

    /// Ends the recording now and forgets it.
    pub fn cancel(&self) {
        let current = self.signal(); // Held, so a request can't begin in between.
        self.cancels.fetch_add(1, Ordering::SeqCst);
        if let Some(signal) = current.as_ref() {
            signal.store(CANCELLED, Ordering::SeqCst);
        }
    }

    fn signal(&self) -> MutexGuard<'_, Option<Arc<AtomicU8>>> {
        self.signal.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `None` if it was cancelled before it began.
    fn begin(&self, ticket: Ticket) -> Result<Option<Session<'_>>, String> {
        let mut current = self.signal();
        if current.is_some() {
            return Err("JARVIS is already listening.".into());
        }
        if self.cancels.load(Ordering::SeqCst) != ticket.0 {
            return Ok(None);
        }
        let signal = Arc::new(AtomicU8::new(LISTENING));
        *current = Some(Arc::clone(&signal));
        Ok(Some(Session(self, signal)))
    }

    fn record(
        &self,
        signal: &AtomicU8,
        progress: &impl Fn(Progress),
    ) -> Result<Option<Vec<f32>>, String> {
        let detector = model::detector(&self.folder)?;
        let microphone = microphone::open(RATE)?;
        let mut endpoint = Endpoint::default();
        let mut speech: Vec<f32> = Vec::new();
        let mut done = 0;
        let mut last_sound = Instant::now();
        loop {
            match signal.load(Ordering::SeqCst) {
                CANCELLED => return Ok(None),
                FINISHED => return Ok(endpoint.heard().then_some(speech)),
                _ => {}
            }
            match microphone.sound.recv_timeout(CHECK) {
                Ok(sound) => {
                    speech.extend(sound?);
                    last_sound = Instant::now();
                }
                Err(RecvTimeoutError::Timeout) if last_sound.elapsed() < SILENT_MICROPHONE => {}
                Err(RecvTimeoutError::Timeout) => {
                    return Err("The microphone isn't sending any sound.".into());
                }
                Err(RecvTimeoutError::Disconnected) => {
                    return Err("The microphone was disconnected.".into());
                }
            }
            while speech.len() - done >= FRAME {
                let frame = &speech[done..done + FRAME];
                done += FRAME;
                progress(Progress::Listening(level(frame)));
                match endpoint.push(is_speech(&detector, frame)) {
                    Turn::Listening => {}
                    Turn::Over => return Ok(Some(speech)),
                    Turn::Nothing if speech.iter().all(|sample| *sample == 0.0) => {
                        return Err(microphone::BLOCKED.into());
                    }
                    Turn::Nothing => return Ok(None),
                }
            }
        }
    }
}

fn is_speech(detector: &VoiceActivityDetector, frame: &[f32]) -> bool {
    detector.accept_waveform(frame);
    while !detector.is_empty() {
        detector.pop(); // The whole recording is kept, so its own segments aren't needed.
    }
    detector.detected()
}

fn level(frame: &[f32]) -> f32 {
    let power = frame.iter().map(|sample| sample * sample).sum::<f32>() / frame.len() as f32;
    (power.sqrt() * 8.0).min(1.0)
}

fn transcribe(recognizer: &OfflineRecognizer, speech: &[f32]) -> String {
    let stream = recognizer.create_stream();
    stream.accept_waveform(RATE as i32, speech);
    recognizer.decode(&stream);
    words(&stream.get_result().map(|result| result.text).unwrap_or_default())
}

/// The model writes sounds as "[music]" or "(coughs)". Those aren't words.
fn words(text: &str) -> String {
    let mut depth = 0_u32;
    let kept: String = text
        .chars()
        .filter(|c| {
            match c {
                '[' | '(' => depth += 1,
                ']' | ')' => {
                    depth = depth.saturating_sub(1);
                    return false;
                }
                _ => {}
            }
            depth == 0
        })
        .collect();
    let kept = kept.trim();
    if kept.chars().any(char::is_alphanumeric) { kept.into() } else { String::new() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sounds_are_not_words() {
        assert_eq!(words(" Open Chrome. "), "Open Chrome.");
        assert_eq!(words("[BLANK_AUDIO]"), "");
        assert_eq!(words("(coughs) close Notepad"), "close Notepad");
        assert_eq!(words(" ... "), "");
    }

    #[test]
    fn one_request_at_a_time_and_cancel_wins() {
        let voice = Voice::new(PathBuf::new());
        let first = voice.begin(voice.ticket()).expect("free").expect("not cancelled");
        assert!(voice.begin(voice.ticket()).is_err());
        let early = voice.ticket();
        voice.cancel();
        voice.finish();
        assert_eq!(first.1.load(Ordering::SeqCst), CANCELLED);
        drop(first);
        assert!(voice.begin(early).expect("free").is_none());
        assert!(voice.begin(voice.ticket()).expect("free").is_some());
    }

    #[test]
    fn listening_needs_the_model() {
        let folder = tempfile::tempdir().expect("a folder");
        let voice = Voice::new(folder.path().into());
        assert!(voice.listen(voice.ticket(), &Language::ALL, |_| (), |_| 0).is_err());
        assert!(voice.megabytes(&Language::ALL) > 400);
    }
}
