//! Opens, sees, brings forward and closes a real app.
//!
//! It opens Notepad, so it runs only when asked, on a computer where nobody is working:
//! `cargo test -p jarvis-platform --test apps -- --ignored`. It refuses to start while a
//! Notepad is open.
#![cfg(windows)]

use std::sync::atomic::AtomicBool;
use std::thread;
use std::time::{Duration, Instant};

use jarvis_core::engine::Desktop as _;
use jarvis_core::intent::Action;
use jarvis_platform::ThisComputer;
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowTextW, IsWindowVisible, SW_MINIMIZE, ShowWindow,
};
use windows::core::BOOL;

fn notepad() -> Option<HWND> {
    unsafe extern "system" fn look(window: HWND, found: LPARAM) -> BOOL {
        let mut title = [0; 100];
        // SAFETY: `found` is the local below, which outlives the enumeration, and the title
        // is a live local with its true size.
        unsafe {
            let length = GetWindowTextW(window, &mut title);
            let title = String::from_utf16_lossy(&title[..usize::try_from(length).unwrap_or(0)]);
            if title.ends_with("Notepad") && IsWindowVisible(window).as_bool() {
                *(found.0 as *mut Option<HWND>) = Some(window);
            }
        }
        true.into()
    }
    let mut found = None;
    // SAFETY: see `look`.
    unsafe { EnumWindows(Some(look), LPARAM(&raw mut found as isize)) }.expect("windows");
    found
}

fn run(action: &Action) -> Result<String, String> {
    ThisComputer.run(action, &AtomicBool::new(false))
}

#[test]
#[ignore = "opens and closes Notepad"]
fn a_real_app_opens_shows_and_closes() {
    let open = || ThisComputer.open_windows(Some("Notepad")).expect("windows");
    assert!(open().is_empty(), "close Notepad first");
    let name = ThisComputer.app_called("note pad").expect("Notepad is installed");

    assert_eq!(run(&Action::Open(name.clone())), Ok("Notepad is open.".into()));
    let seen = open();
    assert_eq!(seen.len(), 1);
    assert!(!seen[0].is_minimized);
    let all = ThisComputer.open_windows(None).expect("windows");
    assert!(all.iter().any(|window| window.title == seen[0].title));

    let window = notepad().expect("its window");
    // SAFETY: takes no pointers.
    let _ = unsafe { ShowWindow(window, SW_MINIMIZE) }; // Returns the earlier state.
    let start = Instant::now();
    while !open()[0].is_minimized && start.elapsed() < Duration::from_secs(5) {
        thread::sleep(Duration::from_millis(50));
    }
    assert!(open()[0].is_minimized);
    assert_eq!(run(&Action::Show(name.clone())), Ok("Notepad is in front.".into()));
    assert!(!open()[0].is_minimized);

    let start = Instant::now();
    println!("{:?} after {:?}", run(&Action::Close(name)), start.elapsed());
    assert!(open().is_empty());
}
