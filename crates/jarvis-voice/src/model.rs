//! The speech models, each fetched once from a fixed release and checked against the
//! exact file that was tested.
//!
//! - English: Whisper base by OpenAI (MIT), converted by the sherpa-onnx project.
//! - Hindi and Telugu: IndicConformer by AI4Bharat (MIT), converted by others.
//! - Speech detector: Silero (MIT).

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;
use std::sync::atomic::AtomicBool;

use jarvis_download::{Download, Held, Source, told};
use sherpa_onnx::{
    OfflineRecognizer, OfflineRecognizerConfig, SileroVadModelConfig, SpokenLanguageIdentification,
    SpokenLanguageIdentificationConfig, VadModelConfig, VoiceActivityDetector,
};

use crate::{FRAME, Language, RATE};

const DETECTOR: Download = Download {
    source: Source::Web(
        "https://github.com/k2-fsa/sherpa-onnx\
         /releases/download/asr-models/silero_vad.onnx",
    ),
    held: Held {
        name: "detector.onnx",
        size: 643_854,
        sha256: "9e2449e1087496d8d4caba907f23e0bd3f78d91fa552479bb9c23ac09cbb1fd6",
    },
};
const ENGLISH: Download = Download {
    source: Source::Web(
        "https://github.com/k2-fsa/sherpa-onnx\
         /releases/download/asr-models/sherpa-onnx-whisper-base.tar.bz2",
    ),
    held: Held {
        name: "english.download",
        size: 207_557_382,
        sha256: "911b2083efd7c0dca2ac3b358b75222660dc09fb716d64fbfc417ba6c99ff3de",
    },
};
const HINDI_MODEL: Download = Download {
    source: Source::Web(
        "https://github.com/vimora-studio/voice-models\
         /releases/download/sherpa-onnx-indicconformer-hi-ctc-int8/model.int8.onnx",
    ),
    held: Held {
        name: "hindi.onnx",
        size: 137_507_239,
        sha256: "00da0b531b40ca5e85047d228be4737d3d2b2a7c3b02cb47b43c74a512a7db3e",
    },
};
const HINDI_TOKENS: Download = Download {
    source: Source::Web(
        "https://github.com/vimora-studio/voice-models\
         /releases/download/sherpa-onnx-indicconformer-hi-ctc-int8/tokens.txt",
    ),
    held: Held {
        name: "hindi.txt",
        size: 2_700,
        sha256: "152e58dc9469feb8f74fb006245616ad7cd91b3f7a5ace72ec53f970db10c981",
    },
};
const TELUGU_MODEL: Download = Download {
    source: Source::Web(
        "https://github.com/saeedtechshop/transly-speech-packs\
         /releases/download/indic-v1/indicconformer-te-int8-matmul.onnx",
    ),
    held: Held {
        name: "telugu.onnx",
        size: 186_479_075,
        sha256: "b99c4ce95c572a50d4f484a88cc7e8b502e2f2ba3d725c5a1937f12ff8536819",
    },
};
const TELUGU_TOKENS: Download = Download {
    source: Source::Web(
        "https://github.com/saeedtechshop/transly-speech-packs\
         /releases/download/indic-v1/indicconformer-te-tokens.txt",
    ),
    held: Held {
        name: "telugu.txt",
        size: 2_706,
        sha256: "dc0b7bbb9eca8d3c8aebf1eb86e3144c90d692b4008cf5a32d46437b942b23ac",
    },
};
/// Taken out of the English archive.
const FILES: [Held; 3] = [
    Held {
        name: "base-encoder.int8.onnx",
        size: 29_120_534,
        sha256: "0b8fb1304b6109976038efff5ace81720e00386f3ff6b54ee8c75291ca0a1e11",
    },
    Held {
        name: "base-decoder.int8.onnx",
        size: 130_672_026,
        sha256: "9759d217388a01b3a4c7c15533201067b48ae819c4daafc8624e64b9409dc02d",
    },
    Held {
        name: "base-tokens.txt",
        size: 816_730,
        sha256: "b34b360dbb493e781e479794586d661700670d65564001f23024971d1f2fa126",
    },
];

/// Deletes a damaged file, so that it is offered for download again.
fn check(file: &Held, folder: &Path) -> Result<(), String> {
    if file.is_intact(folder) {
        return Ok(());
    }
    let _ = fs::remove_file(folder.join(file.name)); // It may be gone already.
    Err("A speech model is damaged. Press Talk to download it again.".into())
}

/// What must be on the disk for a language.
fn held(language: Language) -> Vec<Held> {
    match language {
        Language::English => [&[DETECTOR.held][..], &FILES].concat(),
        _ => downloads(language).iter().map(|download| download.held).collect(),
    }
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
    downloads(language).iter().map(|download| download.held.size).sum::<u64>() / 1_000_000
}

/// Looks at the files too, so a deleted or cut-off one is offered for download again.
pub fn is_installed(folder: &Path, language: Language) -> bool {
    folder.join(mark(language)).is_file()
        && held(language).iter().all(|file| file.has_its_size(folder))
}

/// `progress` gets the bytes received so far.
pub fn install(
    folder: &Path,
    language: Language,
    stop: &AtomicBool,
    progress: impl Fn(u64),
) -> Result<(), String> {
    fs::create_dir_all(folder).map_err(told)?;
    let mut before = 0;
    for download in downloads(language) {
        download.install(folder, stop, |done| progress(before + done))?;
        before += download.held.size;
    }
    if language == Language::English {
        let archive = folder.join(ENGLISH.held.name);
        unpack(File::open(&archive).map_err(told)?, folder)?;
        let _ = fs::remove_file(&archive); // Only wastes space if it stays.
    }
    fs::write(folder.join(mark(language)), "").map_err(told)
}

/// Takes only the files it needs, by name, so no path inside the archive is used.
fn unpack(archive: impl Read, folder: &Path) -> Result<(), String> {
    let mut missing = FILES.to_vec();
    let mut archive = tar::Archive::new(bzip2::read::BzDecoder::new(archive));
    for entry in archive.entries().map_err(told)? {
        let mut entry = entry.map_err(told)?;
        let path = entry.path().map_err(told)?.into_owned();
        let Some(index) =
            missing.iter().position(|file| path.file_name() == Some(file.name.as_ref()))
        else {
            continue;
        };
        let mut file = File::create(folder.join(missing.remove(index).name)).map_err(told)?;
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
    // The library ends the whole app on a damaged word list, so check that first. The
    // networks are large, and it only refuses those, so they are checked after a failure.
    let files = held(language);
    for file in files.iter().filter(|file| file.name.ends_with(".txt")) {
        check(file, folder)?;
    }
    let mut config = OfflineRecognizerConfig::default();
    let model = &mut config.model_config;
    model.num_threads = 4;
    let (network, tokens) = match language {
        Language::English => {
            model.whisper.encoder = path(folder, FILES[0].name);
            model.whisper.decoder = path(folder, FILES[1].name);
            model.whisper.language = Some("en".into());
            model.whisper.task = Some("transcribe".into());
            (None, FILES[2].name)
        }
        Language::Hindi => (Some(HINDI_MODEL.held.name), HINDI_TOKENS.held.name),
        Language::Telugu => (Some(TELUGU_MODEL.held.name), TELUGU_TOKENS.held.name),
    };
    model.nemo_ctc.model = network.and_then(|name| path(folder, name));
    model.tokens = path(folder, tokens);
    OfflineRecognizer::create(&config).ok_or_else(|| {
        let damaged = files.iter().find_map(|file| check(file, folder).err());
        damaged.unwrap_or_else(|| {
            format!(
                "The {language:?} speech model can't be opened. The computer may be low on memory."
            )
        })
    })
}

/// Tells languages apart with the English model, which was trained on all of them.
pub fn identifier(folder: &Path) -> Option<SpokenLanguageIdentification> {
    let mut config = SpokenLanguageIdentificationConfig::default();
    config.whisper.encoder = path(folder, FILES[0].name);
    config.whisper.decoder = path(folder, FILES[1].name);
    config.num_threads = 4;
    SpokenLanguageIdentification::create(&config)
}

pub fn detector(folder: &Path) -> Result<VoiceActivityDetector, String> {
    let config = VadModelConfig {
        silero_vad: SileroVadModelConfig {
            model: path(folder, DETECTOR.held.name),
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
    VoiceActivityDetector::create(&config, 35.0).ok_or_else(|| {
        let damaged = check(&DETECTOR.held, folder).err();
        damaged.unwrap_or_else(|| "The speech detector can't be opened.".into())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let names = FILES.map(|file| file.name);
        let all = pack(&["other", names[0], names[1], names[2]]);
        assert!(unpack(&all[..], folder.path()).is_ok());
        assert!(names.iter().all(|name| folder.path().join(name).is_file()));
        assert!(!folder.path().join("other").exists());
        assert!(unpack(&pack(&names[..2])[..], folder.path()).is_err());
    }

    #[test]
    fn a_damaged_model_does_not_count_as_installed() {
        let folder = tempfile::tempdir().expect("a folder");
        let make = |name: &str, size| {
            File::create(folder.path().join(name)).expect("made").set_len(size).expect("sized");
        };
        for download in downloads(Language::Hindi) {
            make(download.held.name, download.held.size);
        }
        assert!(!is_installed(folder.path(), Language::Hindi));
        make(&mark(Language::Hindi), 0);
        assert!(is_installed(folder.path(), Language::Hindi));
        // The right size, but not the right words.
        assert!(recognizer(folder.path(), Language::Hindi).is_err_and(|e| e.contains("damaged")));
        assert!(!is_installed(folder.path(), Language::Hindi));
        make(HINDI_TOKENS.held.name, HINDI_TOKENS.held.size);
        make(HINDI_MODEL.held.name, 5);
        assert!(!is_installed(folder.path(), Language::Hindi));
    }
}
