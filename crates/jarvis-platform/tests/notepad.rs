//! Types a long text from one real Notepad into another.
//!
//! It opens and ends Notepads, so it runs only when asked, on a computer where
//! nobody is working: `cargo test --release -p jarvis-platform -- --ignored --nocapture`.
//! `JARVIS_TEST_LINES` sets how much to type.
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
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetWindowThreadProcessId, SW_SHOWNOACTIVATE, SWP_NOZORDER, SetWindowPos,
    ShowWindow,
};
use windows::core::{HSTRING, PCWSTR, w};

/// Ends the Notepad it started, even if the test fails.
struct Notepad(Child);
impl Drop for Notepad {
    fn drop(&mut self) {
        let _ = self.0.kill(); // It may have ended already.
        let _ = self.0.wait();
    }
}

fn open(file: Option<&str>, title: &str, left: i32) -> Notepad {
    let app = Notepad(Command::new("notepad.exe").args(file).spawn().expect("Notepad"));
    let started = Instant::now();
    let title = HSTRING::from(title);
    let window: HWND = loop {
        // SAFETY: the strings and the process number outlive the calls.
        let found = unsafe { FindWindowW(w!("Notepad"), PCWSTR(title.as_ptr())) };
        let mut process = 0;
        if let Ok(window) = found {
            // SAFETY: as above.
            unsafe { GetWindowThreadProcessId(window, Some(&raw mut process)) };
            assert_eq!(process, app.0.id(), "another Notepad is open");
            break window;
        }
        assert!(started.elapsed() < Duration::from_secs(60), "{title} never opened");
        thread::sleep(Duration::from_millis(50));
    };
    // SAFETY: takes no pointers.
    unsafe {
        let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
        SetWindowPos(window, None, left, 0, 500, 600, SWP_NOZORDER).expect("moved");
    }
    app
}

#[test]
#[ignore = "opens and ends Notepads"]
fn types_a_long_text_from_right_to_left() {
    let count = env::var("JARVIS_TEST_LINES").map_or(20_000, |n| n.parse().expect("a number"));
    let mut text = String::new();
    for line in 1..=count {
        writeln!(text, "{line}: The quick brown fox जल्दी से ఎగిరి 🙂 over the lazy dog.\r")
            .expect("written");
    }
    let file = env::temp_dir().join("jarvis-long.txt");
    fs::write(&file, &text).expect("a file");
    let _right = open(file.to_str(), "jarvis-long.txt - Notepad", 510);
    let _left = open(None, "Untitled - Notepad", 0);

    let start = Instant::now();
    let said = ThisComputer.run(&Action::Retype(Side::Right), &AtomicBool::new(false));
    let took = start.elapsed();
    let megabytes = text.len() / 1_000_000;
    println!("{count} lines, {megabytes} MB of UTF-8, in {took:.2?}: {said:?}");
    assert!(said.expect("typed").ends_with("every character matches."));

    // A second time, the left window has text, which must stay as it is.
    let again = ThisComputer.run(&Action::Retype(Side::Right), &AtomicBool::new(false));
    assert!(again.expect_err("refused").contains("already has text"));
    fs::remove_file(&file).expect("removed");
}
