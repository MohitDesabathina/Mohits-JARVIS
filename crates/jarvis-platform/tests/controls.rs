//! Presses, fills in and scrolls the controls of a small app made for this test.
//!
//! It shows a window, so it runs only when asked:
//! `cargo test -p jarvis-platform --test controls -- --ignored`.
#![cfg(windows)]

use std::process::{Child, Command};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};
use std::{env, thread};

use jarvis_core::engine::Desktop as _;
use jarvis_core::intent::Action;
use jarvis_platform::ThisComputer;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    BS_AUTOCHECKBOX, CreateWindowExW, DefWindowProcW, DispatchMessageW, ES_MULTILINE, ES_PASSWORD,
    GetDlgItem, GetMessageW, GetWindowTextW, HMENU, MSG, RegisterClassW, SetWindowTextW,
    TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE, WM_COMMAND, WNDCLASSW, WS_CHILD,
    WS_OVERLAPPEDWINDOW, WS_VISIBLE, WS_VSCROLL,
};
use windows::core::{HSTRING, PCWSTR, w};

const APP: &str = "JARVIS practice app";
const COUNT: i32 = 1;
const NOTHING: i32 = 2;
const STATUS: i32 = 9;

/// "Count" adds one to the label, so pressing it twice shows.
extern "system" fn answer(window: HWND, message: u32, first: WPARAM, second: LPARAM) -> LRESULT {
    if message == WM_COMMAND && first.0 as i32 == COUNT {
        // SAFETY: the label is a child of this live window, and the buffer a live local.
        unsafe {
            let label = GetDlgItem(Some(window), STATUS).expect("the label");
            let mut text = [0; 40];
            let length = GetWindowTextW(label, &mut text);
            let text = String::from_utf16_lossy(&text[..usize::try_from(length).unwrap_or(0)]);
            let count: u32 = text.trim_start_matches("Pressed ").parse().expect("a number");
            let _ = SetWindowTextW(label, &HSTRING::from(format!("Pressed {}", count + 1)));
        }
    }
    // SAFETY: passes on what Windows gave.
    unsafe { DefWindowProcW(window, message, first, second) }
}

/// The practice app itself. The real test starts it as a program of its own, because
/// JARVIS never looks at its own windows.
#[test]
#[ignore = "started by the other test"]
fn practice_app() {
    if env::var_os("JARVIS_PRACTICE_APP").is_none() {
        return;
    }
    // SAFETY: every string is a constant or outlives its call, and the class stays
    // registered until the program ends.
    unsafe {
        let class = WNDCLASSW {
            lpfnWndProc: Some(answer),
            lpszClassName: w!("JarvisPracticeApp"),
            ..Default::default()
        };
        assert_ne!(RegisterClassW(&raw const class), 0);
        let title = HSTRING::from(APP);
        let window = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("JarvisPracticeApp"),
            &title,
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            50,
            50,
            640,
            560,
            None,
            None,
            None,
            None,
        )
        .expect("a window");
        let add = |class: PCWSTR, text: &str, style: i32, id: i32, y: i32, height: i32| {
            let style = WS_CHILD | WS_VISIBLE | WINDOW_STYLE(style as u32);
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class,
                &HSTRING::from(text),
                style,
                20,
                y,
                300,
                height,
                Some(window),
                Some(HMENU(id as usize as *mut _)),
                None,
                None,
            )
            .expect("a control");
        };
        let lines: Vec<_> = (1..200).map(|n| format!("line {n}")).collect();
        add(w!("BUTTON"), "&Count", 0, COUNT, 10, 25);
        add(w!("BUTTON"), "Nothing", 0, NOTHING, 40, 25);
        add(w!("BUTTON"), "Twin", 0, 3, 70, 25);
        add(w!("BUTTON"), "Twin", 0, 4, 100, 25);
        add(w!("BUTTON"), "Remember me", BS_AUTOCHECKBOX, 5, 130, 25);
        // An edit box takes its name from the label before it.
        add(w!("STATIC"), "City:", 0, 20, 160, 20);
        add(w!("EDIT"), "", 0, 6, 180, 25);
        add(w!("STATIC"), "Secret word:", 0, 21, 210, 20);
        add(w!("EDIT"), "", ES_PASSWORD, 7, 230, 25);
        add(w!("STATIC"), "Lines:", 0, 22, 260, 20);
        let long = ES_MULTILINE | WS_VSCROLL.0 as i32;
        add(w!("EDIT"), &lines.join("\r\n"), long, 8, 280, 120);
        add(w!("STATIC"), "Pressed 0", 0, STATUS, 420, 20);
        let mut message = MSG::default();
        while GetMessageW(&raw mut message, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&raw const message);
            DispatchMessageW(&raw const message);
        }
    }
}

struct Practice(Child);

impl Practice {
    fn start() -> Self {
        let program = env::current_exe().expect("this program");
        let started = Command::new(program)
            .args(["practice_app", "--exact", "--ignored"])
            .env("JARVIS_PRACTICE_APP", "1")
            .spawn()
            .expect("the practice app");
        let practice = Self(started);
        let start = Instant::now();
        while ThisComputer.open_windows(Some(APP)).expect("windows").is_empty() {
            assert!(start.elapsed() < Duration::from_secs(10), "no window");
            thread::sleep(Duration::from_millis(50));
        }
        thread::sleep(Duration::from_millis(300)); // Its controls follow the window.
        practice
    }
}

impl Drop for Practice {
    fn drop(&mut self) {
        let _ = self.0.kill(); // It may have ended by itself.
        let _ = self.0.wait();
    }
}

fn run(action: &Action) -> Result<String, String> {
    let start = Instant::now();
    let result = ThisComputer.run(action, &AtomicBool::new(false));
    println!("{} => {result:?} after {:?}", action.describe(), start.elapsed());
    result
}

fn press(control: &str) -> Result<String, String> {
    run(&Action::Press { control: control.into(), app: APP.into() })
}

fn enter(text: &str, field: &str) -> Result<String, String> {
    run(&Action::Enter { text: text.into(), field: field.into(), app: APP.into() })
}

#[test]
#[ignore = "shows a window"]
fn controls_are_found_used_once_and_checked() {
    let practice = Practice::start();
    let names = ThisComputer.controls(APP).expect("controls");
    println!("{names:?}");
    for name in ["Count", "Nothing", "Twin", "Remember me"] {
        assert!(names.iter().any(|each| each.replace('&', "") == name), "{name}");
    }

    assert!(press("count").expect("pressed").ends_with("its window changed."));
    assert!(press("Nothing").expect("pressed").contains("can't see that anything changed"));
    assert!(press("Twin").expect_err("two of them").starts_with("2 things"));
    assert!(press("Coun").expect_err("no such name").contains("can't find"));
    assert!(press("Remember me").expect("ticked").contains("is on"));
    assert!(press("Remember me").expect("cleared").contains("is off"));

    let stopped = Action::Press { control: "Count".into(), app: APP.into() };
    let stopped = ThisComputer.run(&stopped, &AtomicBool::new(true));
    assert!(stopped.expect_err("stopped").starts_with("Stopped"));

    assert!(enter("Hyderabad हैदराबाद", "city").expect("typed").starts_with("I typed it"));
    assert!(enter("Delhi", "city").expect_err("not empty").contains("already has text"));
    let replace = |text: &str, field: &str| {
        run(&Action::Replace { text: text.into(), field: field.into(), app: APP.into() })
    };
    assert!(replace("Delhi", "city").expect("written over").starts_with("I typed it"));
    assert!(replace("x", "lines").expect_err("a document").contains("several lines"));
    assert!(replace("x", "secret word").is_err());
    assert!(enter("x", "secret word").is_err(), "a password box, whatever its name");
    assert!(enter("x", "password").is_err());
    assert!(enter("x", "lines").is_err(), "not empty");

    let scroll = |down| run(&Action::Scroll { app: APP.into(), down }).expect("scrolled");
    assert!(scroll(false).contains("already at the top"));
    assert!(scroll(true).starts_with("I scrolled down"));
    assert!(scroll(false).starts_with("I scrolled up"));

    drop(practice);
    assert!(press("Count").expect_err("gone").contains("can't see an open window"));
}
