//! Runs a command-line tool with bounded time and output.
//!
//! The tool gets an empty working folder and an allowlisted environment. When
//! [`run`] returns, for any reason, the tool and everything it started are gone.
//! On Windows that also holds if JARVIS itself crashes.

use std::collections::HashMap;
use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};
use std::{env, fs, io, thread};

const MAX_OUTPUT: u64 = 5_000_000;
const POLL: Duration = Duration::from_millis(50);

/// API keys are absent on purpose: with one set, the AI tools can bill per token
/// instead of using the subscription.
const ENVIRONMENT: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "TMPDIR",
    "TEMP",
    "TMP",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_CACHE_HOME",
    "XDG_STATE_HOME",
    "USERPROFILE",
    "USERNAME",
    "USERDOMAIN",
    "HOMEDRIVE",
    "HOMEPATH",
    "APPDATA",
    "LOCALAPPDATA",
    "PROGRAMDATA",
    "PROGRAMFILES",
    "PROGRAMFILES(X86)",
    "SYSTEMROOT",
    "SYSTEMDRIVE",
    "WINDIR",
    "COMSPEC",
    "PATHEXT",
    "PROCESSOR_ARCHITECTURE",
    "NUMBER_OF_PROCESSORS",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "NO_PROXY",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "NODE_EXTRA_CA_CERTS",
    "CLAUDE_CONFIG_DIR",
    "CODEX_HOME",
];

#[derive(Debug)]
pub struct Output {
    pub success: bool,
    pub stdout: String,
    pub stderr: String,
}

#[derive(Debug)]
pub enum Failure {
    Start(io::Error),
    Stopped,
    TimedOut,
    TooMuchOutput,
}

fn environment() -> HashMap<OsString, OsString> {
    env::vars_os()
        .filter(|(name, _)| {
            name.to_str()
                .is_some_and(|name| ENVIRONMENT.iter().any(|e| e.eq_ignore_ascii_case(name)))
        })
        .collect()
}

/// Searches absolute folders only, so nothing in the current folder ever runs.
/// An app started from the desktop may miss the shell's PATH, so the places the
/// installers use are searched too.
pub fn find(name: &str) -> Option<PathBuf> {
    let path = env::var_os("PATH").unwrap_or_default();
    let home = env::home_dir().unwrap_or_default();
    let extra = if cfg!(windows) {
        let npm = env::var_os("APPDATA").map(|folder| Path::new(&folder).join("npm"));
        let codex = env::var_os("LOCALAPPDATA")
            .map(|folder| Path::new(&folder).join("Programs/OpenAI/Codex/bin"));
        vec![home.join(".local").join("bin"), npm.unwrap_or_default(), codex.unwrap_or_default()]
    } else {
        vec![home.join(".local/bin"), "/opt/homebrew/bin".into(), "/usr/local/bin".into()]
    };
    let names = if cfg!(windows) {
        vec![format!("{name}.exe"), format!("{name}.cmd")]
    } else {
        vec![name.to_string()]
    };
    env::split_paths(&path)
        .chain(extra)
        .filter(|folder| folder.is_absolute())
        .flat_map(|folder| names.iter().map(move |name| folder.join(name)).collect::<Vec<_>>())
        .find(|file| file.is_file())
}

struct ScratchFolder(PathBuf);

impl ScratchFolder {
    fn new() -> io::Result<Self> {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let number = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        let name = format!("jarvis-{}-{nanos}-{number}", std::process::id());
        let path = env::temp_dir().join(name);
        fs::create_dir(&path)?; // Fails if it exists, so nobody can plant files in it.
        Ok(Self(path))
    }
}

impl Drop for ScratchFolder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0); // Best effort: it is in the temp folder.
    }
}

#[cfg(unix)]
mod tree {
    use super::{Child, Command, io};
    use std::os::unix::process::CommandExt;

    /// The tool's process group.
    pub struct Tree(i32);

    pub fn prepare(command: &mut Command) {
        command.process_group(0);
    }

    impl Tree {
        pub fn new(child: &Child) -> io::Result<Self> {
            i32::try_from(child.id()).map(Self).map_err(io::Error::other)
        }

        pub fn kill(&self) {
            // SAFETY: kill takes no pointers. The group is the one `prepare` made.
            unsafe { libc::kill(-self.0, libc::SIGKILL) };
        }
    }
}

#[cfg(windows)]
mod tree {
    use super::{Child, Command, io};
    use std::os::windows::io::AsRawHandle;
    use std::os::windows::process::CommandExt;
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
    };
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject, TerminateJobObject,
    };
    use windows::Win32::System::Threading::{
        CREATE_NO_WINDOW, CREATE_SUSPENDED, OpenThread, ResumeThread, THREAD_SUSPEND_RESUME,
    };

    /// A job object that ends its processes when the last handle closes.
    pub struct Tree(HANDLE);

    pub fn prepare(command: &mut Command) {
        command.creation_flags(CREATE_NO_WINDOW.0 | CREATE_SUSPENDED.0);
    }

    /// Starts the tool, which `prepare` left suspended. Security software may have
    /// added a thread of its own, so this resumes every thread.
    fn resume(process: u32) -> io::Result<()> {
        let mut entry = THREADENTRY32 {
            dwSize: u32::try_from(size_of::<THREADENTRY32>()).map_err(io::Error::other)?,
            ..Default::default()
        };
        // SAFETY: `entry` is a live local that states its size, and each handle is
        // closed once after its last use.
        unsafe {
            let threads = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0)?;
            let mut result = Err(io::Error::other("the new process has no thread"));
            let mut found = Thread32First(threads, &raw mut entry);
            while found.is_ok() {
                if entry.th32OwnerProcessID == process {
                    result = resume_thread(entry.th32ThreadID);
                    if result.is_err() {
                        break;
                    }
                }
                found = Thread32Next(threads, &raw mut entry);
            }
            let _ = CloseHandle(threads);
            result
        }
    }

    fn resume_thread(id: u32) -> io::Result<()> {
        // SAFETY: the handle is closed once, after its last use.
        unsafe {
            let thread = OpenThread(THREAD_SUSPEND_RESUME, false, id)?;
            let failed = ResumeThread(thread) == u32::MAX;
            let error = io::Error::last_os_error();
            let _ = CloseHandle(thread);
            if failed { Err(error) } else { Ok(()) }
        }
    }

    impl Tree {
        pub fn new(child: &Child) -> io::Result<Self> {
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let size = u32::try_from(size_of_val(&limits)).map_err(io::Error::other)?;
            // SAFETY: `limits` outlives the call and `size` is its size. The child
            // handle is valid while `child` is borrowed. `Tree` owns the job handle.
            unsafe {
                let tree = Self(CreateJobObjectW(None, None)?);
                SetInformationJobObject(
                    tree.0,
                    JobObjectExtendedLimitInformation,
                    (&raw const limits).cast(),
                    size,
                )?;
                AssignProcessToJobObject(tree.0, HANDLE(child.as_raw_handle()))?;
                resume(child.id())?; // Only now, so nothing it starts escapes the job.
                Ok(tree)
            }
        }

        pub fn kill(&self) {
            // SAFETY: the handle is open until `drop`.
            let _ = unsafe { TerminateJobObject(self.0, 1) };
        }
    }

    impl Drop for Tree {
        fn drop(&mut self) {
            // SAFETY: this is the only owner, and it closes the handle once.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
}

/// Reads on its own thread, because a full pipe would block the tool.
fn read(pipe: Option<impl Read + Send + 'static>) -> mpsc::Receiver<Vec<u8>> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(pipe) = pipe {
            // An error means the pipe broke; what arrived before it still counts.
            let _ = pipe.take(MAX_OUTPUT + 1).read_to_end(&mut bytes);
        }
        let _ = sender.send(bytes);
    });
    receiver
}

/// Kills the tool's whole tree on every way out of [`run`].
struct Running {
    child: Child,
    tree: Option<tree::Tree>,
}

impl Drop for Running {
    fn drop(&mut self) {
        if let Some(tree) = &self.tree {
            tree.kill();
        }
        let _ = self.child.kill(); // Fails only if it already ended.
        let _ = self.child.wait();
    }
}

/// `stop` is polled about 20 times a second.
pub fn run(
    program: &Path,
    arguments: &[&str],
    input: &str,
    timeout: Duration,
    stop: &dyn Fn() -> bool,
) -> Result<Output, Failure> {
    if stop() {
        return Err(Failure::Stopped);
    }
    let folder = ScratchFolder::new().map_err(Failure::Start)?;
    let mut command = Command::new(program);
    command
        .args(arguments)
        .env_clear()
        .envs(environment())
        .current_dir(&folder.0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    tree::prepare(&mut command);
    let child = command.spawn().map_err(Failure::Start)?;
    let mut running = Running { child, tree: None };
    running.tree = Some(tree::Tree::new(&running.child).map_err(Failure::Start)?);

    let child = &mut running.child;
    if let Some(mut pipe) = child.stdin.take() {
        let input = input.as_bytes().to_vec();
        // A write fails if the tool exits early; its own output says why.
        thread::spawn(move || pipe.write_all(&input));
    }
    let stdout = read(child.stdout.take());
    let stderr = read(child.stderr.take());
    let deadline = Instant::now() + timeout;
    let collect = |pipe: &mpsc::Receiver<Vec<u8>>| loop {
        if stop() {
            return Err(Failure::Stopped);
        }
        if Instant::now() >= deadline {
            return Err(Failure::TimedOut);
        }
        match pipe.recv_timeout(POLL) {
            Ok(bytes) if bytes.len() as u64 > MAX_OUTPUT => return Err(Failure::TooMuchOutput),
            Ok(bytes) => return Ok(String::from_utf8_lossy(&bytes).into_owned()),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Ok(String::new()),
        }
    };
    let (stdout, stderr) = (collect(&stdout)?, collect(&stderr)?);
    loop {
        if let Some(status) = running.child.try_wait().map_err(Failure::Start)? {
            return Ok(Output { success: status.success(), stdout, stderr });
        }
        if stop() {
            return Err(Failure::Stopped);
        }
        if Instant::now() >= deadline {
            return Err(Failure::TimedOut);
        }
        thread::sleep(POLL);
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn sh(script: &str, input: &str, ms: u64, stop: &dyn Fn() -> bool) -> Result<Output, Failure> {
        run(Path::new("/bin/sh"), &["-c", script], input, Duration::from_millis(ms), stop)
    }

    #[test]
    fn passes_input_and_returns_output() {
        let big = "x".repeat(300_000);
        let output = sh("cat; echo oops >&2; exit 3", &big, 5_000, &|| false).expect("output");
        assert_eq!(output.stdout.len(), big.len());
        assert_eq!((output.success, output.stderr.trim()), (false, "oops"));
    }

    #[test]
    fn survives_a_tool_that_ignores_its_input() {
        assert!(sh("exit 0", &"x".repeat(300_000), 5_000, &|| false).expect("output").success);
    }

    #[test]
    fn a_stop_or_timeout_kills_grandchildren() {
        let marker = tempfile::NamedTempFile::new().expect("a file");
        let script = format!("(sleep 1; echo alive > {}) & wait", marker.path().display());
        assert!(matches!(sh(&script, "", 200, &|| false), Err(Failure::TimedOut)));
        let polls = AtomicUsize::new(0);
        let stop = || polls.fetch_add(1, Ordering::Relaxed) > 2;
        assert!(matches!(sh(&script, "", 5_000, &stop), Err(Failure::Stopped)));
        thread::sleep(Duration::from_millis(1_300));
        assert_eq!(fs::read_to_string(marker.path()).expect("contents"), "");
    }

    #[test]
    fn output_is_bounded() {
        assert!(matches!(sh("yes", "", 20_000, &|| false), Err(Failure::TooMuchOutput)));
    }

    #[test]
    fn a_missing_program_is_an_error() {
        let result = run(Path::new("/nope"), &[], "", Duration::from_secs(1), &|| false);
        assert!(matches!(result, Err(Failure::Start(_))));
    }

    #[test]
    fn the_tool_sees_no_other_variables_and_an_empty_folder() {
        let output = sh("env; ls -A", "", 5_000, &|| false).expect("output").stdout;
        assert!(!output.contains("CARGO"), "{output}");
        assert!(output.contains("PATH="), "{output}");
    }
}

#[cfg(all(test, windows))]
mod windows_tests {
    use super::*;

    fn batch(folder: &Path, script: &str) -> PathBuf {
        let file = folder.join("tool.cmd");
        fs::write(&file, format!("@echo off\r\n{script}\r\n")).expect("a script");
        file
    }

    #[test]
    fn a_batch_tool_gets_empty_arguments_and_input() {
        let folder = tempfile::TempDir::new().expect("a folder");
        let tool = batch(folder.path(), "echo [%~1][%~2][%~3]\r\nfindstr x");
        let limit = Duration::from_secs(20);
        let output = run(&tool, &["--tools", "", "--next"], "xyz\r\n", limit, &|| false);
        let text = output.expect("output").stdout;
        assert!(text.contains("[--tools][][--next]") && text.contains("xyz"), "{text}");
    }

    #[test]
    fn a_timeout_ends_everything_the_tool_started() {
        let folder = tempfile::TempDir::new().expect("a folder");
        let marker = folder.path().join("alive.txt");
        let child = folder.path().join("child.cmd");
        let script =
            format!("@ping -n 4 127.0.0.1 >nul\r\n@echo alive > \"{}\"\r\n", marker.display());
        fs::write(&child, script).expect("a script");
        let script =
            format!("start /b cmd /c \"{}\"\r\nping -n 20 127.0.0.1 >nul", child.display());
        let tool = batch(folder.path(), &script);
        let result = run(&tool, &[], "", Duration::from_secs(1), &|| false);
        assert!(matches!(result, Err(Failure::TimedOut)), "{result:?}");
        thread::sleep(Duration::from_secs(4));
        assert!(!marker.exists());
    }
}
