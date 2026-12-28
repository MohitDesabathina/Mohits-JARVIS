//! Checks speech recognition on recordings, without a microphone.
//!
//! `cargo run --release -p jarvis-voice --example hear -- MODELS FILE.wav...` prints
//! what each recording says and what JARVIS would do. The models are downloaded into
//! MODELS if they aren't there. The recordings must be 16 kHz, one channel.

use std::sync::atomic::AtomicBool;
use std::time::Instant;

use jarvis_core::intent::{Action, Intent, parse};
use jarvis_voice::{Language, Voice};
use jiff::Zoned;

fn score(text: &str) -> u8 {
    match parse(text, &Zoned::now()) {
        Intent::Unknown(_) => 0,
        Intent::Act(Action::Search(_)) => 1,
        _ => 2,
    }
}

fn main() -> Result<(), String> {
    let mut arguments = std::env::args().skip(1);
    let models = arguments.next().ok_or("Give the folder for the models.")?;
    let voice = Voice::new(models.into());
    voice.install(&Language::ALL, &AtomicBool::new(false), |percent| eprint!("\r{percent}%"))?;
    for file in arguments {
        let sound = sherpa_onnx::Wave::read(&file).ok_or(format!("{file} can't be read"))?;
        let started = Instant::now();
        let text = voice.transcribe(sound.samples(), &Language::ALL, score)?.unwrap_or_default();
        let ms = started.elapsed().as_millis();
        println!("{file}\t{ms} ms\t{text}\t{:?}", parse(&text, &Zoned::now()));
    }
    Ok(())
}
