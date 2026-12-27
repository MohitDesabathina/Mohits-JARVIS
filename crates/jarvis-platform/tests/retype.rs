//! Types long texts between real windows of real apps.
//!
//! It opens and ends apps, so it runs only when asked, on a computer where nobody is
//! working: `cargo test --release -p jarvis-platform --test retype -- --ignored
//! --nocapture --test-threads=1`. `JARVIS_TEST_LINES` sets how much to type.
#![cfg(windows)]

use std::fmt::Write as _;
use std::process::{Child, Command};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};
use std::{env, fs, thread};

use jarvis_core::engine::Desktop as _;
use jarvis_core::intent::Action;
use jarvis_core::retype::Side;
use jarvis_platform::ThisComputer;
use tempfile::TempDir;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowExW, GetWindowTextW, SW_SHOWNOACTIVATE, SWP_NOZORDER, SendMessageW,
    SetWindowPos, ShowWindow, WM_GETTEXT, WM_GETTEXTLENGTH,
};
use windows::core::{BOOL, HSTRING, PCWSTR};

const NOTEPAD: &str = "notepad.exe";
const NOTEPAD_PLUS: &str = r"C:\Program Files\Notepad++\notepad++.exe";
const CHROME: &str = r"C:\Program Files\Google\Chrome\Application\chrome.exe";
const LEFT: i32 = 0;
const RIGHT: i32 = 510;

/// Ends the app it started, even if the test fails.
struct App {
    process: Child,
    window: HWND,
}
impl Drop for App {
    fn drop(&mut self) {
        let _ = self.process.kill(); // It may have ended already.
        let _ = self.process.wait();
        thread::sleep(Duration::from_millis(500)); // Until its window is gone.
    }
}

fn window_titled(part: &str) -> Option<HWND> {
    unsafe extern "system" fn add(handle: HWND, list: LPARAM) -> BOOL {
        // SAFETY: `list` is the vector below, which outlives the enumeration.
        unsafe { &mut *(list.0 as *mut Vec<HWND>) }.push(handle);
        true.into()
    }
    let mut handles: Vec<HWND> = Vec::new();
    // SAFETY: see `add`.
    unsafe { EnumWindows(Some(add), LPARAM(&raw mut handles as isize)) }.expect("windows");
    handles.into_iter().find(|handle| {
        let mut title = [0u16; 512];
        // SAFETY: the buffer is a live local.
        let length = unsafe { GetWindowTextW(*handle, &mut title) };
        String::from_utf16_lossy(&title[..length as usize]).contains(part)
    })
}

fn open(program: &str, arguments: &[&str], title: &str, left: i32) -> App {
    assert!(window_titled(title).is_none(), "{title} is open already");
    let mut process = Command::new(program).args(arguments).spawn().expect(program);
    let started = Instant::now();
    let window = loop {
        if let Some(window) = window_titled(title) {
            break window;
        }
        if started.elapsed() > Duration::from_secs(60) {
            let _ = process.kill();
            panic!("{title} never opened");
        }
        thread::sleep(Duration::from_millis(50));
    };
    // SAFETY: takes no pointers.
    unsafe {
        let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
        SetWindowPos(window, None, left, 0, 500, 600, SWP_NOZORDER).expect("moved");
    }
    thread::sleep(Duration::from_millis(500));
    App { process, window }
}

fn empty_notepad(left: i32) -> App {
    open(NOTEPAD, &[], "Untitled - Notepad", left)
}

/// What the app's text area holds, with plain newlines.
fn typed(app: &App, class: &str) -> String {
    let class = HSTRING::from(class);
    // SAFETY: the strings and the buffer outlive the calls.
    unsafe {
        let area = FindWindowExW(Some(app.window), None, PCWSTR(class.as_ptr()), PCWSTR::null());
        let area = area.expect("a text area");
        let length = SendMessageW(area, WM_GETTEXTLENGTH, None, None).0 as usize;
        let mut text = vec![0u16; length + 1];
        let (size, start) = (WPARAM(text.len()), LPARAM(text.as_mut_ptr() as isize));
        let copied = SendMessageW(area, WM_GETTEXT, Some(size), Some(start)).0 as usize;
        String::from_utf16(&text[..copied]).expect("text").replace("\r\n", "\n")
    }
}

fn sample(lines: usize) -> String {
    let mut text = String::new();
    for line in 1..=lines {
        writeln!(text, "{line}: The quick brown fox जल्दी से ఎగిరి 🙂 over the lazy dog.")
            .expect("text");
    }
    text
}

fn retype(what: &str, lines: usize) -> Result<String, String> {
    let start = Instant::now();
    let said = ThisComputer.run(&Action::Retype(Side::Right), &AtomicBool::new(false));
    println!("{what}: {lines} lines in {:.2?}: {said:?}", start.elapsed());
    said
}

fn many() -> usize {
    env::var("JARVIS_TEST_LINES").map_or(20_000, |lines| lines.parse().expect("a number"))
}

#[test]
#[ignore = "opens and ends apps"]
fn from_notepad_to_notepad_and_only_when_empty() {
    let (folder, text) = (TempDir::new().expect("a folder"), sample(many()));
    let file = folder.path().join("long.txt");
    fs::write(&file, text.replace('\n', "\r\n")).expect("a file");
    let _right = open(NOTEPAD, &[file.to_str().expect("a path")], "long.txt - Notepad", RIGHT);
    let left = empty_notepad(LEFT);
    let said = retype("Notepad to Notepad", many()).expect("typed");
    assert!(said.ends_with("every character matches."));
    assert!(typed(&left, "Edit") == text);
    // Now the left window has text, which must stay as it is.
    let again = retype("again", 0).expect_err("refused");
    assert!(again.contains("already has text"), "{again}");
    assert!(typed(&left, "Edit") == text);
}

#[test]
#[ignore = "opens and ends apps"]
fn from_notepad_to_notepad_plus_plus() {
    let (folder, text) = (TempDir::new().expect("a folder"), sample(many()));
    let file = folder.path().join("long.txt");
    fs::write(&file, text.replace('\n', "\r\n")).expect("a file");
    let _right = open(NOTEPAD, &[file.to_str().expect("a path")], "long.txt - Notepad", RIGHT);
    let left = open(NOTEPAD_PLUS, &["-multiInst", "-nosession"], "- Notepad++", LEFT);
    retype("Notepad to Notepad++", many()).expect("typed");
    assert!(typed(&left, "Scintilla") == text);
}

#[test]
#[ignore = "opens and ends apps"]
fn from_a_chrome_page_to_notepad() {
    const LINES: usize = 20_000;
    let (folder, text) = (TempDir::new().expect("a folder"), sample(LINES));
    let page = folder.path().join("page.html");
    let html = format!("<meta charset=utf-8><title>long page</title><pre>{text}</pre>");
    fs::write(&page, html).expect("a file");
    let profile = format!("--user-data-dir={}", folder.path().join("profile").display());
    let page = page.to_str().expect("a path");
    let arguments = [&profile, "--no-first-run", "--no-default-browser-check", page];
    let _right = open(CHROME, &arguments, "long page - ", RIGHT);
    let left = empty_notepad(LEFT);
    retype("Chrome to Notepad", LINES).expect("typed");
    let found = typed(&left, "Edit");
    assert_eq!(found.lines().count(), LINES);
    assert!(found.trim_end() == text.trim_end(), "{:?}", found.lines().take(3).collect::<Vec<_>>());
}
