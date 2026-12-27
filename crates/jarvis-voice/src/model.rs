//! The speech models, each fetched once from a fixed release and checked against the
//! exact file that was tested.
//!
//! - English: Whisper base by OpenAI (MIT), converted by the sherpa-onnx project.
//! - Hindi and Telugu: IndicConformer by AI4Bharat (MIT), converted by others.
//! - Speech detector: Silero (MIT).

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::Path;
use std::time::Duration;

use sha2::{Digest, Sha256};
use sherpa_onnx::{
    OfflineRecognizer, OfflineRecognizerConfig, SileroVadModelConfig, SpokenLanguageIdentification,
    SpokenLanguageIdentificationConfig, VadModelConfig, VoiceActivityDetector,
};

use ureq::tls::{RootCerts, TlsConfig};

use crate::{FRAME, Language, RATE};

const SHERPA: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models";
const HINDI: &str = "https://github.com/vimora-studio/voice-models/releases/download/\
    sherpa-onnx-indicconformer-hi-ctc-int8";
const TELUGU: &str =
    "https://github.com/saeedtechshop/transly-speech-packs/releases/download/indic-v1";

const DETECTOR: Download = Download {
    source: SHERPA,
    name: "silero_vad.onnx",
    saved: "detector.onnx",
    size: 643_854,
    sha256: "9e2449e1087496d8d4caba907f23e0bd3f78d91fa552479bb9c23ac09cbb1fd6",
};
const ENGLISH: Download = Download {
    source: SHERPA,
    name: "sherpa-onnx-whisper-base.tar.bz2",
    saved: "english.download",
    size: 207_557_382,
    sha256: "911b2083efd7c0dca2ac3b358b75222660dc09fb716d64fbfc417ba6c99ff3de",
};
const HINDI_MODEL: Download = Download {
    source: HINDI,
    name: "model.int8.onnx",
    saved: "hindi.onnx",
    size: 137_507_239,
    sha256: "00da0b531b40ca5e85047d228be4737d3d2b2a7c3b02cb47b43c74a512a7db3e",
};
const HINDI_TOKENS: Download = Download {
    source: HINDI,
    name: "tokens.txt",
    saved: "hindi.txt",
    size: 2_700,
    sha256: "152e58dc9469feb8f74fb006245616ad7cd91b3f7a5ace72ec53f970db10c981",
};
const TELUGU_MODEL: Download = Download {
    source: TELUGU,
    name: "indicconformer-te-int8-matmul.onnx",
    saved: "telugu.onnx",
    size: 186_479_075,
    sha256: "b99c4ce95c572a50d4f484a88cc7e8b502e2f2ba3d725c5a1937f12ff8536819",
};
const TELUGU_TOKENS: Download = Download {
    source: TELUGU,
    name: "indicconformer-te-tokens.txt",
    saved: "telugu.txt",
    size: 2_706,
    sha256: "dc0b7bbb9eca8d3c8aebf1eb86e3144c90d692b4008cf5a32d46437b942b23ac",
};
/// Taken out of the English archive.
const FILES: [&str; 3] = ["base-encoder.int8.onnx", "base-decoder.int8.onnx", "base-tokens.txt"];

struct Download {
    source: &'static str,
    name: &'static str,
    saved: &'static str,
    size: u64,
    /// Checked before the file is used, so a changed or damaged one is refused.
    sha256: &'static str,
}

fn downloads(language: Language) -> &'static [&'static Download] {
    match language {
        Language::English => &[&DETECTOR, &ENGLISH],
        Language::Hindi => &[&DETECTOR, &HINDI_MODEL, &HINDI_TOKENS],
        Language::Telugu => &[&DETECTOR, &TELUGU_MODEL, &TELUGU_TOKENS],
    }
}

/// Written last, so a half-finished download never counts as installed.
fn mark(language: Language) -> String {
    format!("{language:?}.ready")
}

pub fn megabytes(language: Language) -> u64 {
    downloads(language).iter().map(|download| download.size).sum::<u64>() / 1_000_000
}

fn told(error: impl std::fmt::Display) -> String {
    format!("The speech model could not be downloaded: {error}")
}

pub fn is_installed(folder: &Path, language: Language) -> bool {
    folder.join(mark(language)).is_file()
}

/// `progress` gets the bytes received so far.
pub fn install(folder: &Path, language: Language, progress: impl Fn(u64)) -> Result<(), String> {
    fs::create_dir_all(folder).map_err(told)?;
    let mut before = 0;
    for download in downloads(language) {
        let to = folder.join(download.saved);
        let part = folder.join(format!("{}.part", download.saved));
        fetch(download, &part, |done| progress(before + done))?;
        fs::rename(&part, &to).map_err(told)?;
        before += download.size;
    }
    if language == Language::English {
        let archive = folder.join(ENGLISH.saved);
        unpack(File::open(&archive).map_err(told)?, folder)?;
        let _ = fs::remove_file(&archive); // Only wastes space if it stays.
    }
    fs::write(folder.join(mark(language)), "").map_err(told)
}

fn fetch(download: &Download, to: &Path, progress: impl Fn(u64)) -> Result<(), String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        // The computer's own trusted certificates, as its browsers use.
        .tls_config(TlsConfig::builder().root_certs(RootCerts::PlatformVerifier).build())
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_global(Some(Duration::from_secs(60 * 60)))
        .build()
        .into();
    let mut reply =
        agent.get(format!("{}/{}", download.source, download.name)).call().map_err(told)?;
    save(reply.body_mut().as_reader(), download, to, progress)
}

fn save(
    mut from: impl Read,
    download: &Download,
    to: &Path,
    progress: impl Fn(u64),
) -> Result<(), String> {
    let mut file = File::create(to).map_err(told)?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 256 * 1024];
    let mut done = 0;
    loop {
        let count = from.read(&mut buffer).map_err(told)?;
        if count == 0 {
            break;
        }
        done += count as u64;
        if done > download.size {
            return Err(told("it is larger than expected"));
        }
        hash.update(&buffer[..count]);
        file.write_all(&buffer[..count]).map_err(told)?;
        progress(done);
    }
    let hash: String = hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect();
    if hash != download.sha256 {
        let _ = fs::remove_file(to);
        return Err(told("it is incomplete or was changed"));
    }
    file.sync_all().map_err(told)
}

/// Takes only the files it needs, by name, so no path inside the archive is used.
fn unpack(archive: impl Read, folder: &Path) -> Result<(), String> {
    let mut missing = FILES.to_vec();
    let mut archive = tar::Archive::new(bzip2::read::BzDecoder::new(archive));
    for entry in archive.entries().map_err(told)? {
        let mut entry = entry.map_err(told)?;
        let path = entry.path().map_err(told)?.into_owned();
        let Some(index) = missing.iter().position(|name| path.file_name() == Some(name.as_ref()))
        else {
            continue;
        };
        let mut file = File::create(folder.join(missing.remove(index))).map_err(told)?;
        io::copy(&mut entry, &mut file).map_err(told)?;
        file.sync_all().map_err(told)?;
        if missing.is_empty() {
            return Ok(());
        }
    }
    Err(told("the archive is missing a file"))
}

fn path(folder: &Path, name: &str) -> Option<String> {
    folder.join(name).to_str().map(Into::into)
}

pub fn recognizer(folder: &Path, language: Language) -> Result<OfflineRecognizer, String> {
    let mut config = OfflineRecognizerConfig::default();
    let model = &mut config.model_config;
    model.num_threads = 4;
    let (network, tokens) = match language {
        Language::English => {
            model.whisper.encoder = path(folder, FILES[0]);
            model.whisper.decoder = path(folder, FILES[1]);
            model.whisper.language = Some("en".into());
            model.whisper.task = Some("transcribe".into());
            (None, FILES[2])
        }
        Language::Hindi => (Some(HINDI_MODEL.saved), HINDI_TOKENS.saved),
        Language::Telugu => (Some(TELUGU_MODEL.saved), TELUGU_TOKENS.saved),
    };
    model.nemo_ctc.model = network.and_then(|name| path(folder, name));
    model.tokens = path(folder, tokens);
    OfflineRecognizer::create(&config)
        .ok_or_else(|| format!("The {language:?} speech model can't be opened."))
}

/// Tells languages apart with the English model, which was trained on all of them.
pub fn identifier(folder: &Path) -> Option<SpokenLanguageIdentification> {
    let mut config = SpokenLanguageIdentificationConfig::default();
    config.whisper.encoder = path(folder, FILES[0]);
    config.whisper.decoder = path(folder, FILES[1]);
    config.num_threads = 4;
    SpokenLanguageIdentification::create(&config)
}

pub fn detector(folder: &Path) -> Result<VoiceActivityDetector, String> {
    let config = VadModelConfig {
        silero_vad: SileroVadModelConfig {
            model: path(folder, DETECTOR.saved),
            threshold: 0.5,
            min_silence_duration: 0.1,
            min_speech_duration: 0.1,
            window_size: FRAME as i32,
            max_speech_duration: 30.0,
        },
        sample_rate: RATE as i32,
        num_threads: 1,
        ..Default::default()
    };
    VoiceActivityDetector::create(&config, 35.0)
        .ok_or_else(|| "The speech detector can't be opened.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    const HELLO: Download = Download {
        source: "",
        name: "hello",
        saved: "hello",
        size: 5,
        sha256: "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824",
    };

    #[test]
    fn only_the_expected_file_is_kept() {
        let folder = tempfile::tempdir().expect("a folder");
        let to = folder.path().join("file");
        assert!(save(&b"hello"[..], &HELLO, &to, |_| ()).is_ok());
        assert!(save(&b"hullo"[..], &HELLO, &to, |_| ()).is_err());
        assert!(!to.exists());
        assert!(save(&b"hel"[..], &HELLO, &to, |_| ()).is_err());
        assert!(save(&b"hello there"[..], &HELLO, &to, |_| ()).is_err());
    }

    #[test]
    fn unpacks_by_name_and_reports_a_missing_file() {
        let pack = |names: &[&str]| {
            let mut tar = tar::Builder::new(Vec::new());
            for name in names {
                let mut header = tar::Header::new_gnu();
                header.set_size(2);
                header.set_cksum();
                tar.append_data(&mut header, format!("a/{name}"), &b"ok"[..]).expect("added");
            }
            let mut packed = Vec::new();
            bzip2::read::BzEncoder::new(
                &tar.into_inner().expect("a tar")[..],
                bzip2::Compression::fast(),
            )
            .read_to_end(&mut packed)
            .expect("packed");
            packed
        };
        let folder = tempfile::tempdir().expect("a folder");
        let all = pack(&["other", FILES[0], FILES[1], FILES[2]]);
        assert!(unpack(&all[..], folder.path()).is_ok());
        assert!(FILES.iter().all(|name| folder.path().join(name).is_file()));
        assert!(!folder.path().join("other").exists());
        assert!(unpack(&pack(&FILES[..2])[..], folder.path()).is_err());
    }
}
