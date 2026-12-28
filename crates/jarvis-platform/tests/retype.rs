//! Types long texts between real windows of real apps.
//!
//! It opens and ends apps, so it runs only when asked, on a computer where nobody is
//! working: `cargo test --release -p jarvis-platform --test retype -- --ignored
//! --nocapture --test-threads=1`. `JARVIS_TEST_LINES` sets how much to type. It refuses to
//! start while a Notepad that it didn't open is open: Windows 11 could add a tab to it.
#![cfg(windows)]

use std::cell::RefCell;
use std::fmt::Write as _;
use std::process::{Child, Command};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use std::{env, fs, thread};

use jarvis_core::engine::Desktop as _;
use jarvis_core::intent::Action;
use jarvis_core::retype::Side;
use jarvis_platform::ThisComputer;
use tempfile::TempDir;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Controls::{EM_GETSEL, EM_REPLACESEL, EM_SETSEL};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, EnumWindows, GetClassNameW, GetWindowTextW, IsWindow, IsWindowVisible,
    PostMessageW, SMTO_NORMAL, SW_SHOWNOACTIVATE, SWP_NOZORDER, SendMessageTimeoutW, SetCursorPos,
    SetWindowPos, ShowWindow, WM_CLOSE, WM_GETTEXT, WM_GETTEXTLENGTH, WM_SETTEXT,
};
use windows::core::{BOOL, HSTRING, w};

const NOTEPAD: &str = "notepad.exe";
const NOTEPAD_PLUS: &str = r"C:\Program Files\Notepad++\notepad++.exe";
const CHROME: &str = r"C:\Program Files\Google\Chrome\Application\chrome.exe";
const LEFT: i32 = 0;
const RIGHT: i32 = 510;

/// Whether a window has only the test's own tab, with only the test's text.
fn holds_only(areas: &[HWND], area: HWND, text: Option<&str>, holds: &str) -> bool {
    areas == [area] && text == Some(holds)
}

#[test]
fn a_notepad_with_anything_else_stays_open() {
    let [one, two] = [1usize, 2].map(|handle| HWND(handle as *mut _));
    assert!(holds_only(&[one], one, Some("text"), "text"));
    assert!(!holds_only(&[one, two], one, Some("text"), "text"));
    assert!(!holds_only(&[two], one, Some("text"), "text"));
    assert!(!holds_only(&[], one, Some("text"), "text"));
    assert!(!holds_only(&[one], one, Some("text and more"), "text"));
    assert!(!holds_only(&[one], one, None, "text"));
}

/// The Notepad windows that these tests opened. No other one may be touched.
static OURS: Mutex<Vec<isize>> = Mutex::new(Vec::new());

/// Ends the app it started, even if the test fails.
struct App {
    process: Child,
    window: HWND,
    /// If it is Notepad, its only text area.
    notepad: Option<HWND>,
    /// Whether it was opened without a file. Then it is emptied before the end, so Windows
    /// 11 doesn't bring the text back next time.
    scratch: bool,
    /// What the test knows to be in it. Any other text is somebody's, and stays.
    holds: RefCell<String>,
}
impl Drop for App {
    fn drop(&mut self) {
        // One process may own every Notepad window, somebody else's too, so Notepad is never
        // killed. Its window is asked to close.
        if let Some(area) = self.notepad {
            let is_ours = || {
                let areas = text_areas(self.window);
                holds_only(&areas, area, content(area).as_deref(), &self.holds.borrow())
            };
            if self.scratch && is_ours() {
                // SAFETY: the text is a constant. A closed window makes the call fail.
                unsafe { send(area, WM_SETTEXT, 0, w!("").0 as isize) };
                self.holds.borrow_mut().clear();
            }
            if !is_ours() {
                println!("a test's Notepad holds other text or tabs, so it stays open");
                return;
            }
            // SAFETY: takes no pointers.
            let _ = unsafe { PostMessageW(Some(self.window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
            let asked = Instant::now();
            // SAFETY: takes no pointers.
            while unsafe { IsWindow(Some(self.window)) }.as_bool() {
                if asked.elapsed() > Duration::from_secs(5) {
                    println!("a test's Notepad window didn't close by itself");
                    break;
                }
                thread::sleep(Duration::from_millis(50));
            }
        } else {
            let _ = self.process.kill(); // It may have ended already.
            let _ = self.process.wait();
        }
        thread::sleep(Duration::from_millis(500)); // Until its window is gone.
    }
}

unsafe extern "system" fn add(handle: HWND, list: LPARAM) -> BOOL {
    // SAFETY: `list` is the caller's vector, which outlives the enumeration.
    unsafe { &mut *(list.0 as *mut Vec<HWND>) }.push(handle);
    true.into()
}

fn all_windows() -> Vec<HWND> {
    let mut handles: Vec<HWND> = Vec::new();
    // SAFETY: see `add`.
    unsafe { EnumWindows(Some(add), LPARAM(&raw mut handles as isize)) }.expect("windows");
    handles
}

fn class_of(window: HWND) -> String {
    let mut class = [0u16; 64];
    // SAFETY: the buffer is a live local.
    let length = unsafe { GetClassNameW(window, &mut class) };
    String::from_utf16_lossy(&class[..length as usize]).to_lowercase()
}

/// The text areas at any depth: Windows 11 puts Notepad's inside another window, and those
/// of other tabs are hidden.
fn text_areas(window: HWND) -> Vec<HWND> {
    let mut handles: Vec<HWND> = Vec::new();
    // SAFETY: see `add`. The result is documented as unused.
    let _ = unsafe { EnumChildWindows(Some(window), Some(add), LPARAM(&raw mut handles as isize)) };
    handles.retain(|handle| {
        let class = class_of(*handle);
        class == "edit" || class == "scintilla" || class.starts_with("richedit")
    });
    handles
}

fn window_titled(part: &str) -> Option<HWND> {
    all_windows().into_iter().find(|handle| {
        let mut title = [0u16; 512];
        // SAFETY: the buffer is a live local.
        let length = unsafe { GetWindowTextW(*handle, &mut title) };
        String::from_utf16_lossy(&title[..length as usize]).contains(part)
    })
}

/// Fails if somebody else's Notepad is open.
fn only_our_notepads() {
    let ours = OURS.lock().expect("the list");
    let others = all_windows()
        .into_iter()
        .filter(|window| class_of(*window) == "notepad" && !ours.contains(&(window.0 as isize)));
    assert_eq!(others.count(), 0, "a Notepad is open, perhaps since a test that failed");
}

fn open(program: &str, arguments: &[&str], title: &str, left: i32) -> App {
    assert!(
        window_titled(title).is_none(),
        "{title} is open already, perhaps since a test that failed"
    );
    let before = all_windows();
    if program == NOTEPAD {
        only_our_notepads();
    }
    let mut process = Command::new(program).args(arguments).spawn().expect(program);
    let started = Instant::now();
    let window = loop {
        if let Some(window) = window_titled(title) {
            break window;
        }
        if started.elapsed() > Duration::from_secs(60) {
            if program != NOTEPAD {
                let _ = process.kill();
            }
            panic!("{title} never opened");
        }
        thread::sleep(Duration::from_millis(50));
    };
    // A window that was there already isn't this test's to move, fill or close.
    assert!(
        !before.contains(&window),
        "{title} opened inside another window, perhaps one left by a test that failed"
    );
    let file = arguments.first().filter(|_| program == NOTEPAD);
    let holds = file.map(|file| fs::read_to_string(file).expect("the file"));
    let holds = holds.unwrap_or_default().replace("\r\n", "\n");
    let notepad = (program == NOTEPAD).then(|| only_area(window, &holds));
    if program == NOTEPAD {
        OURS.lock().expect("the list").push(window.0 as isize);
    }
    // SAFETY: takes no pointers.
    unsafe {
        let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
        SetWindowPos(window, None, left, 0, 500, 600, SWP_NOZORDER).expect("moved");
    }
    thread::sleep(Duration::from_millis(500));
    App { process, window, notepad, scratch: arguments.is_empty(), holds: RefCell::new(holds) }
}

/// The one text area of a new Notepad, once it holds this. Windows 11 may bring back
/// somebody's tabs in it. Then this stops before the test changes anything.
fn only_area(window: HWND, holds: &str) -> HWND {
    let started = Instant::now();
    let loaded = || match text_areas(window)[..] {
        [area] => content(area).is_some_and(|text| text == holds),
        _ => false,
    };
    while !loaded() {
        assert!(
            started.elapsed() < Duration::from_secs(60),
            "the new Notepad should have one tab, with only the test's text"
        );
        thread::sleep(Duration::from_millis(50));
    }
    thread::sleep(Duration::from_secs(1)); // Until other tabs would be there too.
    let areas = text_areas(window);
    assert_eq!(areas.len(), 1, "the new Notepad should have one tab");
    areas[0]
}

fn empty_notepad(left: i32) -> App {
    open(NOTEPAD, &[], "Untitled - Notepad", left)
}

/// Sends one message, and gives up on an app that hangs.
///
/// # Safety
/// `first` and `second` must be what `message` asks for, and outlive the call.
unsafe fn send(area: HWND, message: u32, first: usize, second: isize) -> Option<usize> {
    let mut result = 0;
    // SAFETY: see above. The result is a live local.
    let answered = unsafe {
        SendMessageTimeoutW(
            area,
            message,
            WPARAM(first),
            LPARAM(second),
            SMTO_NORMAL,
            60_000,
            Some(&raw mut result),
        )
    };
    (answered.0 != 0).then_some(result)
}

/// What a text area holds, with plain newlines.
fn content(area: HWND) -> Option<String> {
    // SAFETY: the buffer has the size that is given, and outlives the call.
    let text = unsafe {
        let mut text = vec![0u16; send(area, WM_GETTEXTLENGTH, 0, 0)? + 1];
        let copied = send(area, WM_GETTEXT, text.len(), text.as_mut_ptr() as isize)?;
        text.truncate(copied);
        text
    };
    Some(plain(&class_of(area), &String::from_utf16(&text).ok()?))
}

/// Only a rich text area ends its lines with a lone return.
fn plain(class: &str, text: &str) -> String {
    let text = text.replace("\r\n", "\n");
    if class.starts_with("richedit") { text.replace('\r', "\n") } else { text }
}

#[test]
fn a_lost_newline_is_noticed() {
    assert_eq!(plain("richeditd2dpt", "a\rb\r\nc"), "a\nb\nc");
    assert_eq!(plain("edit", "a\rb\r\nc"), "a\rb\nc");
    assert_eq!(plain("scintilla", "a\rb"), "a\rb");
}

/// What the app's visible text area holds.
fn typed(app: &App) -> String {
    // SAFETY: takes no pointers.
    let visible = |area: &HWND| unsafe { IsWindowVisible(*area) }.as_bool();
    let area = text_areas(app.window).into_iter().find(visible).expect("a text area");
    content(area).expect("its text")
}

fn sample(lines: usize) -> String {
    let mut text = String::new();
    for line in 1..=lines {
        writeln!(text, "{line}: The quick brown fox जल्दी से ఎగిరి 🙂 over the lazy dog.")
            .expect("text");
    }
    text
}

/// Types the right window into the left one.
fn retype(what: &str, lines: usize, left: &App) -> Result<String, String> {
    let start = Instant::now();
    let said = ThisComputer.run(&Action::Retype(Side::Right), &AtomicBool::new(false));
    println!("{what}: {lines} lines in {:.2?}: {said:?}", start.elapsed());
    if said.is_ok() {
        // JARVIS has just checked that this is what it typed.
        *left.holds.borrow_mut() = typed(left);
    }
    said
}

/// Checks the left window against the right one.
fn check(what: &str) -> String {
    let start = Instant::now();
    let said = ThisComputer.run(&Action::Compare(Side::Right), &AtomicBool::new(false));
    println!("Check ({what}) in {:.2?}: {said:?}", start.elapsed());
    said.expect("checked")
}

/// Puts another text in the test's own Notepad.
fn fill(app: &App, text: &str) {
    let text = HSTRING::from(text);
    // SAFETY: the text outlives the call.
    unsafe { send(app.notepad.expect("Notepad"), WM_SETTEXT, 0, text.as_ptr() as isize) };
    app.holds.replace(typed(app));
}

/// Adds text at the end, as a person would.
fn type_by_hand(app: &App, text: &str) {
    let area = app.notepad.expect("Notepad");
    let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
    let end = i32::MAX as usize;
    // SAFETY: the text outlives the call.
    unsafe {
        send(area, EM_SETSEL, end, end as isize);
        send(area, EM_REPLACESEL, 1, text.as_ptr() as isize);
    }
}

/// Everyday English, numbers and code, with indents and empty lines.
fn varied(lines: usize) -> String {
    let words: Vec<_> = "the report shows that monthly revenue increased by 12% while costs in \
        Q3 fell to $4,870 because our team reviewed each invoice before Friday and nobody \
        questioned why shipping from Dallas took 9 days instead of 3 so please confirm with \
        James (ext. 5521) whether zone B-17 will be ready; I'll email john@example.com today"
        .split_whitespace()
        .collect();
    let code = ["if (count == 0) {", "    return null;", "}", "int total = a + b * 2;"];
    let mut state = 7u32;
    let mut next = |below: usize| {
        state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (state >> 16) as usize % below
    };
    let mut text = String::new();
    for line in 1..=lines {
        match next(12) {
            0 if line > 1 && line < lines => {}
            1 => text.push_str(code[next(code.len())]),
            _ => {
                let start = next(words.len());
                let count = 3 + next(5);
                write!(text, "{line}").expect("text");
                words.iter().cycle().skip(start).take(count).for_each(|word| {
                    text.push(' ');
                    text.push_str(word);
                });
            }
        }
        text.push('\n');
    }
    text
}

/// How many letters must change to turn one line into the other.
fn distance(one: &str, two: &str) -> usize {
    let two: Vec<_> = two.chars().collect();
    let mut row: Vec<_> = (0..=two.len()).collect();
    for (index, a) in one.chars().enumerate() {
        let mut corner = std::mem::replace(&mut row[0], index + 1);
        for (at, b) in two.iter().enumerate() {
            let best = (corner + usize::from(a != *b)).min(row[at] + 1).min(row[at + 1] + 1);
            corner = std::mem::replace(&mut row[at + 1], best);
        }
    }
    row[two.len()]
}

fn many() -> usize {
    env::var("JARVIS_TEST_LINES").map_or(20_000, |lines| lines.parse().expect("a number"))
}

#[test]
#[ignore = "opens and ends apps"]
fn from_notepad_to_notepad_and_after_other_text() {
    let (folder, text) = (TempDir::new().expect("a folder"), sample(many()));
    let file = folder.path().join("long.txt");
    fs::write(&file, text.replace('\n', "\r\n")).expect("a file");
    let _right = open(NOTEPAD, &[file.to_str().expect("a path")], "long.txt - Notepad", RIGHT);
    let left = empty_notepad(LEFT);
    let said = retype("Notepad to Notepad", many(), &left).expect("typed");
    assert!(said.ends_with("every character matches."));
    assert!(typed(&left) == text);
    // Now the left window has all of it, and a second time adds nothing.
    let again = retype("again", 0, &left).expect("nothing to do");
    assert!(again.contains("has all of it already"), "{again}");
    assert!(typed(&left) == text);
    let same = check("the same");
    assert!(same.starts_with("Everything is correct."), "{same}");
    // With text of one's own after it, there is still nothing to do.
    type_by_hand(&left, "mine");
    let all = text.clone() + "mine";
    let again = retype("and more", 0, &left).expect("nothing to do");
    assert!(again.contains("has all of it already"), "{again}");
    assert!(typed(&left) == all);
    let differs = check("another line");
    assert!(differs.contains("Not everything matches."), "{differs}");
    // Other text stays, and typing begins at the cursor.
    let area = left.notepad.expect("Notepad");
    let units: Vec<u16> = "one\r\ntwo".encode_utf16().chain([0]).collect();
    // SAFETY: the text outlives the calls.
    unsafe {
        send(area, EM_SETSEL, 0, 0);
        send(area, EM_REPLACESEL, 1, units.as_ptr() as isize);
        // Between the last two letters, however this Notepad counts a line ending.
        let mut end = 0u32;
        send(area, EM_GETSEL, 0, &raw mut end as isize);
        send(area, EM_SETSEL, end as usize - 2, end as isize - 2);
    }
    let said = retype("at the cursor", many(), &left).expect("typed");
    assert!(said.contains("where your cursor was"), "{said}");
    let now = typed(&left);
    assert!(now.starts_with(&format!("one\nt{text}")) && now.ends_with(&format!("wo{all}")));
    // For the end of the test.
    left.holds.replace(now);
}

#[test]
#[ignore = "opens and ends apps"]
fn from_notepad_to_notepad_plus_plus() {
    let (folder, text) = (TempDir::new().expect("a folder"), sample(many()));
    let file = folder.path().join("long.txt");
    fs::write(&file, text.replace('\n', "\r\n")).expect("a file");
    let _right = open(NOTEPAD, &[file.to_str().expect("a path")], "long.txt - Notepad", RIGHT);
    let left = open(NOTEPAD_PLUS, &["-multiInst", "-nosession"], "- Notepad++", LEFT);
    retype("Notepad to Notepad++", many(), &left).expect("typed");
    assert!(typed(&left) == text);
}

#[test]
#[ignore = "opens and ends apps"]
fn a_column_or_parts_selected_in_notepad_plus_plus_stay() {
    // Scintilla's messages, which pass only numbers.
    const SET_MULTIPLE_SELECTION: u32 = 2563;
    const SET_SELECTION: u32 = 2572;
    const ADD_SELECTION: u32 = 2573;
    const SET_RECTANGULAR_CARET: u32 = 2588;
    const SET_RECTANGULAR_ANCHOR: u32 = 2590;
    let folder = TempDir::new().expect("a folder");
    let (source, own) = (folder.path().join("source.txt"), folder.path().join("own.txt"));
    fs::write(&source, "one\r\ntwo\r\n").expect("a file");
    let _right = open(NOTEPAD, &[source.to_str().expect("a path")], "source.txt - Notepad", RIGHT);
    for column in [true, false] {
        fs::write(&own, "abcd\r\nefgh\r\n").expect("a file");
        let own = own.to_str().expect("a path");
        let left = open(NOTEPAD_PLUS, &["-multiInst", "-nosession", own], "- Notepad++", LEFT);
        let visible = |area: &HWND| {
            // SAFETY: takes no pointers.
            unsafe { IsWindowVisible(*area) }.as_bool()
        };
        let area = text_areas(left.window).into_iter().find(visible).expect("a text area");
        // SAFETY: these pass only numbers.
        unsafe {
            if column {
                send(area, SET_RECTANGULAR_ANCHOR, 1, 0);
                send(area, SET_RECTANGULAR_CARET, 9, 0);
            } else {
                send(area, SET_MULTIPLE_SELECTION, 1, 0);
                send(area, SET_SELECTION, 3, 1);
                send(area, ADD_SELECTION, 9, 7);
            }
        }
        let said = retype("beside a selection", 2, &left).expect("typed");
        let now = typed(&left);
        assert_eq!(now.replacen("one\ntwo\n", "", 1), "abcd\nefgh\n", "{said}");
        // Unsaved text would make Notepad++ ask when it ends.
        left.holds.replace(now);
    }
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
    retype("Chrome to Notepad", LINES, &left).expect("typed");
    let found = typed(&left);
    assert_eq!(found.lines().count(), LINES);
    assert!(found.trim_end() == text.trim_end(), "{:?}", found.lines().take(3).collect::<Vec<_>>());
}

/// A page that only draws its text, and answers the wheel after a while, as a remote
/// desktop does.
/// Lines of the brief, which no part of the reading was made with.
fn prose() -> String {
    let cut = |line: &str| line.chars().take(58).collect::<String>().trim_end().to_string();
    let lines = include_str!("../../../docs/BRIEF.md").trim().lines().take(1_000).map(cut);
    lines.collect::<Vec<_>>().join("\n").trim_end().to_string()
}

/// `after` is what the page does once it has drawn its text.
fn drawn(folder: &TempDir, style: &str, delay_ms: usize, text: &str, after: &str) -> App {
    let page = folder.path().join("page.html");
    let html = format!(
        "<meta charset=utf-8><title>drawn page</title>
        <style>body{{margin:0;overflow:hidden}}</style><canvas id=c></canvas><script>
        const lines = {text:?}.split('\\n'), canvas = document.getElementById('c');
        const pen = canvas.getContext('2d', {{alpha: false}}), pitch = 19;
        let first = 0;
        const style = {style:?}.split('|'), of = line => style[line % 7 == 3 ? style.length - 1 : 0];
        const draw = () => {{
          canvas.width = innerWidth; canvas.height = innerHeight;
          pen.fillStyle = '#fff'; pen.fillRect(0, 0, innerWidth, innerHeight);
          pen.fillStyle = '#000'; pen.textBaseline = 'top';
          for (let i = 0; i * pitch < innerHeight; i++) {{
            pen.font = of(first + i);
            pen.fillText(lines[first + i] ?? '', 6, i * pitch + 2);
          }}
          {after}
        }};
        onresize = draw; draw();
        onwheel = event => {{
          const last = Math.max(0, lines.length - Math.floor(innerHeight / pitch));
          const to = Math.min(last, Math.max(0, first + Math.round(event.deltaY * 3 / 100)));
          first = to; setTimeout(draw, {delay_ms});
        }};</script>"
    );
    fs::write(&page, html).expect("a file");
    let profile = format!("--user-data-dir={}", folder.path().join("profile").display());
    let page = page.to_str().expect("a path");
    let arguments = [&profile, "--no-first-run", "--no-default-browser-check", page];
    open(CHROME, &arguments, "drawn page - ", RIGHT)
}

fn from_a_picture(style: &str, delay_ms: usize, text: &str, after: &str, most_wrong: f64) {
    let folder = TempDir::new().expect("a folder");
    let right = drawn(&folder, style, delay_ms, text, after);
    compare(&right, &format!("{style}, {delay_ms} ms"), text, most_wrong);
}

fn enlarge(right: &App) {
    // SAFETY: takes no pointers.
    unsafe { SetWindowPos(right.window, None, RIGHT, 0, 514, 740, SWP_NOZORDER) }.expect("larger");
    thread::sleep(Duration::from_secs(1));
}

/// Reads the window's picture into an empty Notepad.
fn compare(right: &App, what: &str, text: &str, most_wrong: f64) {
    let count = text.lines().count();
    enlarge(right);
    let left = empty_notepad(LEFT);
    let said = retype(&format!("Picture ({what})"), count, &left);
    let found = typed(&left);
    let (wanted, found): (Vec<_>, Vec<_>) = (text.lines().collect(), found.lines().collect());
    let wrong: usize = wanted.iter().zip(&found).map(|(one, two)| distance(one, two)).sum();
    let share = wrong as f64 * 100.0 / text.len() as f64;
    println!("{} of {count} lines, {wrong} letters wrong ({share:.3}%)", found.len());
    let differ = wanted.iter().zip(&found).filter(|(one, two)| one != two);
    differ.take(12).for_each(|(one, two)| println!("  {one:?}\n  {two:?}"));
    said.expect("typed");
    assert_eq!(found.len(), wanted.len());
    assert!(share <= most_wrong);
}

#[test]
#[ignore = "opens and ends apps"]
fn from_a_picture_to_notepad() {
    from_a_picture("14px Consolas", 0, &varied(1_000), "", 0.1);
}

/// The mouse is moved while it reads, and later the run is stopped and asked for again.
#[test]
#[ignore = "opens and ends apps"]
fn from_a_picture_with_interruptions() {
    let (folder, text) = (TempDir::new().expect("a folder"), varied(1_000));
    let right = drawn(&folder, "14px Consolas", 0, &text, "");
    enlarge(&right);
    let left = empty_notepad(LEFT);
    let stop = Arc::new(AtomicBool::new(false));
    let hand = thread::spawn({
        let stop = Arc::clone(&stop);
        move || {
            thread::sleep(Duration::from_millis(1500));
            // SAFETY: takes no pointers.
            unsafe { SetCursorPos(20, 500) }.expect("moved");
            thread::sleep(Duration::from_secs(6));
            stop.store(true, Ordering::Relaxed);
        }
    });
    let said = ThisComputer.run(&Action::Retype(Side::Right), &stop);
    println!("Stopped: {said:?}");
    hand.join().expect("a hand");
    // What it typed so far is the test's own.
    left.holds.replace(typed(&left));
    let why = said.expect_err("stopped");
    assert!(why.contains("You stopped this.") && why.contains("Ask again"), "{why}");
    let first = typed(&left).lines().count();
    assert!((20..950).contains(&first), "{first}");
    retype("Going on", 1_000, &left).expect("typed");
    let found = typed(&left);
    let differ = text.lines().zip(found.lines()).filter(|(one, two)| one != two);
    differ.clone().take(12).for_each(|(one, two)| println!("  {one:?}\n  {two:?}"));
    assert_eq!(found.lines().count(), text.lines().count());
    assert!(differ.count() < 10);
    // A line that is lost and one that is wrong are both found.
    let mut wrong: Vec<_> = found.lines().collect();
    wrong[300] = "wrong";
    wrong.remove(600);
    fill(&left, &wrong.join("\r\n"));
    let said = check("two mistakes");
    assert!(said.contains("Not everything matches"), "{said}");
}

#[test]
#[ignore = "opens and ends apps"]
fn from_a_slow_picture_to_notepad() {
    from_a_picture("14px Segoe UI", 80, &varied(1_000), "", 0.1);
}

#[test]
#[ignore = "opens and ends apps"]
fn from_a_picture_in_calibri() {
    from_a_picture("15px Calibri", 0, &varied(1_000), "", 0.1);
}

#[test]
#[ignore = "opens and ends apps"]
fn from_a_picture_in_courier() {
    from_a_picture("13px Courier New", 0, &varied(1_000), "", 0.2);
}

#[test]
#[ignore = "opens and ends apps"]
fn from_a_picture_of_prose() {
    from_a_picture("15px Arial", 0, &prose(), "", 0.5);
}

/// As a remote desktop on a slow line may send it.
#[test]
#[ignore = "opens and ends apps"]
fn from_a_compressed_picture() {
    let compress = "const small = new Image();
        small.onload = () => pen.drawImage(small, 0, 0);
        small.src = canvas.toDataURL('image/jpeg', 0.8);";
    from_a_picture("14px Segoe UI", 0, &varied(1_000), compress, 2.0);
}

#[test]
#[ignore = "opens and ends apps"]
fn from_a_picture_with_headings() {
    from_a_picture("16px Times New Roman|bold 18px Arial", 0, &prose(), "", 2.0);
}

/// As on a screen that shows everything a quarter larger.
#[test]
#[ignore = "opens and ends apps"]
fn from_a_larger_picture() {
    from_a_picture("17.5px Segoe UI", 0, &varied(1_000), "", 0.1);
}

/// An older kind of app, which places each letter on a whole pixel.
#[test]
#[ignore = "opens and ends apps"]
fn from_a_picture_of_an_older_app() {
    let (folder, text) = (TempDir::new().expect("a folder"), prose());
    let (file, script) = (folder.path().join("text.txt"), folder.path().join("show.ps1"));
    fs::write(&file, &text).expect("a file");
    let show = r#"param($file)
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$lines = [IO.File]::ReadAllLines($file)
$script:first = 0
$form = New-Object Windows.Forms.Form
$form.Text = 'painted window'
$form.BackColor = 'White'
$form.GetType().GetProperty('DoubleBuffered', [Reflection.BindingFlags]'NonPublic,Instance').SetValue($form, $true)
$font = New-Object Drawing.Font('Tahoma', 13, [Drawing.FontStyle]::Regular, [Drawing.GraphicsUnit]::Pixel)
$form.Add_Paint({
  for ($i = 0; $i * 18 -lt $form.ClientSize.Height -and $script:first + $i -lt $lines.Count; $i++) {
    $at = New-Object Drawing.Point(6, ($i * 18 + 2))
    [Windows.Forms.TextRenderer]::DrawText($_.Graphics, $lines[$script:first + $i], $font, $at, [Drawing.Color]::Black, [Windows.Forms.TextFormatFlags]'NoPrefix,NoPadding')
  }
})
$form.Add_MouseWheel({
  $last = [Math]::Max(0, $lines.Count - [Math]::Floor($form.ClientSize.Height / 18))
  $script:first = [Math]::Min($last, [Math]::Max(0, $script:first - $_.Delta / 40))
  $form.Invalidate()
})
$form.ShowDialog()
"#;
    fs::write(&script, show).expect("a file");
    let path = |path: &std::path::Path| path.to_str().expect("a path").to_string();
    let (script, file) = (path(&script), path(&file));
    let arguments =
        ["-NoProfile", "-ExecutionPolicy", "Bypass", "-STA", "-File", &script, "-file", &file];
    let right = open("powershell.exe", &arguments, "painted window", RIGHT);
    compare(&right, "Tahoma 13px in an older app", &text, 1.0);
}
