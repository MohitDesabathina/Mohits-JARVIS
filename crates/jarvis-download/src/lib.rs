//! Fetches the large files JARVIS needs. Each is pinned by address, size and SHA-256,
//! so a changed or damaged one is never used.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};
use ureq::tls::{RootCerts, TlsConfig};

/// How long a download may stand still.
const STALLED: Duration = Duration::from_secs(60);
const CHECK: Duration = Duration::from_millis(200);
const PIECE: usize = 256 * 1024;

/// A file on this computer, as it was when it was tested.
#[derive(Clone, Copy, Debug)]
pub struct Held {
    pub name: &'static str,
    pub size: u64,
    pub sha256: &'static str,
}

impl Held {
    pub fn has_its_size(&self, folder: &Path) -> bool {
        fs::metadata(folder.join(self.name)).is_ok_and(|f| f.is_file() && f.len() == self.size)
    }

    pub fn is_intact(&self, folder: &Path) -> bool {
        self.has_its_size(folder)
            && sha256(&folder.join(self.name)).is_ok_and(|hash| hash == self.sha256)
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Source {
    Web(&'static str),
    /// A file in a public Docker Hub repository, which hands out a free pass first.
    DockerHub(&'static str),
}

#[derive(Clone, Copy, Debug)]
pub struct Download {
    pub source: Source,
    pub held: Held,
}

impl Download {
    /// Puts the checked file in `folder`, unless it is there already. `progress` gets the
    /// bytes received so far. Setting `stop` ends it within a moment.
    pub fn install(
        &self,
        folder: &Path,
        stop: &AtomicBool,
        progress: impl Fn(u64),
    ) -> Result<(), String> {
        if self.held.is_intact(folder) {
            return Ok(());
        }
        let part = folder.join(format!("{}.part", self.held.name));
        let source = self.source;
        let fetched = save(move || source.open(), &self.held, &part, stop, progress);
        if fetched.is_err() {
            let _ = fs::remove_file(&part); // Only wastes space if it stays.
        }
        fetched?;
        fs::rename(&part, folder.join(self.held.name)).map_err(told)
    }
}

impl Source {
    fn open(self) -> Result<impl Read + Send + 'static, String> {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .https_only(true)
            // The computer's own trusted certificates, as its browsers use.
            .tls_config(TlsConfig::builder().root_certs(RootCerts::PlatformVerifier).build())
            // No limit on the whole: a slow connection may take hours, and `save` ends one
            // that stands still. These end most threads that it leaves behind.
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_recv_response(Some(STALLED))
            .build()
            .into();
        let reply = match self {
            Self::Web(address) => agent.get(address).call(),
            Self::DockerHub(path) => {
                let repository = path.split("/blobs/").next().unwrap_or(path);
                let pass = agent
                    .get("https://auth.docker.io/token")
                    .query("service", "registry.docker.io")
                    .query("scope", format!("repository:{repository}:pull"))
                    .call()
                    .and_then(|mut reply| reply.body_mut().read_to_string())
                    .map_err(told)?;
                let pass: serde_json::Value = serde_json::from_str(&pass).map_err(told)?;
                let pass = pass["token"].as_str().ok_or_else(|| told("no pass was given"))?;
                agent
                    .get(format!("https://registry-1.docker.io/v2/{path}"))
                    .header("Authorization", format!("Bearer {pass}"))
                    .call()
            }
        };
        Ok(reply.map_err(told)?.into_body().into_reader())
    }
}

/// Also words the errors of whoever unpacks the file.
pub fn told(error: impl std::fmt::Display) -> String {
    format!("The download didn't work: {error}")
}

/// A file's SHA-256, as lower-case hex.
pub fn sha256(path: &Path) -> io::Result<String> {
    let mut hash = Sha256::new();
    io::copy(&mut File::open(path)?, &mut hash)?;
    Ok(hex(hash))
}

fn hex(hash: Sha256) -> String {
    hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect()
}

fn save<R: Read>(
    open: impl FnOnce() -> Result<R, String> + Send + 'static,
    held: &Held,
    to: &Path,
    stop: &AtomicBool,
    progress: impl Fn(u64),
) -> Result<(), String> {
    save_within(open, held, to, stop, progress, STALLED)
}

fn save_within<R: Read>(
    open: impl FnOnce() -> Result<R, String> + Send + 'static,
    held: &Held,
    to: &Path,
    stop: &AtomicBool,
    progress: impl Fn(u64),
    stalled: Duration,
) -> Result<(), String> {
    // Neither connecting nor reading can be interrupted, so they have their own thread. It
    // ends when the connection does, or when nobody takes what it read.
    let (give, pieces) = sync_channel::<Result<Vec<u8>, String>>(4);
    thread::spawn(move || {
        let mut from = match open() {
            Ok(from) => from,
            Err(error) => {
                let _ = give.send(Err(error)); // Nobody may be waiting any more.
                return;
            }
        };
        loop {
            let mut piece = vec![0; PIECE];
            let read = from.read(&mut piece).map_err(told).map(|count| {
                piece.truncate(count);
                piece
            });
            let is_last = read.as_ref().map_or(true, Vec::is_empty);
            if give.send(read).is_err() || is_last {
                return;
            }
        }
    });
    let mut file = File::create(to).map_err(told)?;
    let mut hash = Sha256::new();
    let mut done = 0;
    let mut last = Instant::now();
    loop {
        if stop.load(Ordering::SeqCst) {
            return Err("The download was stopped.".into());
        }
        let piece = match pieces.recv_timeout(CHECK) {
            Ok(piece) => piece?,
            Err(RecvTimeoutError::Timeout) if last.elapsed() < stalled => continue,
            Err(_) => return Err(told("the connection stopped sending")),
        };
        if piece.is_empty() {
            break;
        }
        last = Instant::now();
        done += piece.len() as u64;
        if done > held.size {
            return Err(told("the file is larger than expected"));
        }
        hash.update(&piece);
        file.write_all(&piece).map_err(told)?;
        progress(done);
    }
    if hex(hash) != held.sha256 {
        return Err(told("the file is incomplete or was changed"));
    }
    file.sync_all().map_err(told)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HELLO: Held = Held {
        name: "hello",
        size: 5,
        sha256: "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824",
    };

    fn go() -> AtomicBool {
        AtomicBool::new(false)
    }

    #[test]
    fn only_the_expected_file_is_accepted() {
        let folder = tempfile::tempdir().expect("a folder");
        let to = folder.path().join("hello");
        assert!(save(|| Ok(&b"hello"[..]), &HELLO, &to, &go(), |_| ()).is_ok());
        assert!(HELLO.is_intact(folder.path()));
        for wrong in [&b"hullo"[..], b"hel", b"hello there", b""] {
            assert!(save(move || Ok(wrong), &HELLO, &to, &go(), |_| ()).is_err());
            assert!(!HELLO.is_intact(folder.path()));
        }
    }

    /// A connection that stays open and sends nothing.
    struct Silent;
    impl Read for Silent {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            thread::sleep(Duration::from_secs(30));
            Ok(0)
        }
    }

    #[test]
    fn a_stalled_or_stopped_download_ends_soon() {
        let folder = tempfile::tempdir().expect("a folder");
        let to = folder.path().join("hello");
        let start = Instant::now();
        let soon = Duration::from_millis(300);
        let stalled = save_within(|| Ok(Silent), &HELLO, &to, &go(), |_| (), soon);
        assert!(stalled.is_err_and(|error| error.contains("stopped sending")));
        let stopped = save(|| Ok(Silent), &HELLO, &to, &AtomicBool::new(true), |_| ());
        assert!(stopped.is_err_and(|error| error.contains("was stopped")));
        // A server that accepts and never answers.
        let never = || -> Result<Silent, String> {
            thread::sleep(Duration::from_secs(30));
            Ok(Silent)
        };
        let silent = save_within(never, &HELLO, &to, &go(), |_| (), soon);
        assert!(silent.is_err_and(|error| error.contains("stopped sending")));
        assert!(start.elapsed() < Duration::from_secs(5));
    }
}
