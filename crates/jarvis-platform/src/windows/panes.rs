//! Reads the text of one window and enters it in another, without the clipboard.
//!
//! A text area is read and filled with the messages that Windows defines for it, and a
//! web page or document is read through UI Automation, as screen readers do. Any other
//! window is read from its picture.

use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, MutexGuard, PoisonError, TryLockError};
use std::time::Duration;

use jarvis_core::retype::Side;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::UI::Controls::{EM_GETSEL, EM_REPLACESEL, EM_SETSEL};
use windows::Win32::UI::WindowsAndMessaging::{
    ES_MULTILINE, ES_PASSWORD, ES_READONLY, EnumChildWindows, GA_ROOT, GWL_STYLE, GetAncestor,
    GetClassNameW, GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, IsIconic,
    IsWindowVisible, SMTO_NORMAL, SendMessageTimeoutW, WM_GETTEXT, WM_GETTEXTLENGTH,
    WindowFromPoint,
};
use windows::core::BOOL;

use windows::Win32::System::Threading::GetCurrentProcessId;

use super::{Done, document, screen, windows};
use crate::retype::{self, Counting, Mark, Page, Place};

/// For one message. Windows waits inside it while the app takes in a whole block.
const PATIENCE: Duration = Duration::from_secs(60);

/// One at a time, so two requests can't mix their text in one window.
static BUSY: Mutex<()> = Mutex::new(());

/// What was typed last and into which text area, to go on there.
static LAST: Mutex<Option<(usize, Mark)>> = Mutex::new(None);

/// Messages of Scintilla, the text area in Notepad++. They pass only numbers.
const SCI_GETLENGTH: u32 = 2006;
const SCI_GETSELECTIONEND: u32 = 2145;
const SCI_SETEMPTYSELECTION: u32 = 2556;
const SCI_GETCODEPAGE: u32 = 2137;
const SCI_GETREADONLY: u32 = 2140;
const UTF_8: usize = 65001;

struct Pane {
    handle: HWND,
    place: RECT,
    /// Whether it is Scintilla rather than one of Windows' own.
    scintilla: bool,
    counting: Counting,
}

impl Pane {
    fn send(&self, message: u32, first: usize, second: isize) -> Result<usize, String> {
        let mut result = 0;
        // SAFETY: callers pass what `message` asks for, and it outlives the call.
        // Windows copies text between the two programs itself, and only while this
        // waits. A window that has closed makes the call fail.
        let answered = unsafe {
            SendMessageTimeoutW(
                self.handle,
                message,
                WPARAM(first),
                LPARAM(second),
                SMTO_NORMAL,
                PATIENCE.as_millis() as u32,
                Some(&raw mut result),
            )
        };
        if answered.0 == 0 {
            return Err("The window stopped answering, or runs as administrator.".into());
        }
        Ok(result)
    }

    /// Puts the cursor there, with nothing selected.
    fn select(&self, place: usize) -> Result<(), String> {
        if self.scintilla {
            // Here `EM_SETSEL` would keep a column or other parts selected, and typing would
            // replace those.
            return self.send(SCI_SETEMPTYSELECTION, place, 0).map(drop);
        }
        self.send(EM_SETSEL, place, place as isize).map(drop)
    }

    fn go_to_end(&self) -> Result<usize, String> {
        if self.scintilla {
            let end = self.send(SCI_GETLENGTH, 0, 0)?;
            return self.select(end).map(|()| end);
        }
        self.select(i32::MAX as usize)?; // Past the end means at the end.
        self.selection().map(|(_, end)| end)
    }

    /// Where the selection begins and ends, as the text area counts.
    fn selection(&self) -> Result<(usize, usize), String> {
        let (mut from, mut to) = (0u32, 0u32);
        // Windows carries the two numbers between the programs.
        self.send(EM_GETSEL, &raw mut from as usize, &raw mut to as isize)?;
        Ok((from as usize, to as usize))
    }

    fn has_style(&self, style: i32) -> bool {
        // SAFETY: takes no pointers. A closed window has no style.
        unsafe { GetWindowLongW(self.handle, GWL_STYLE) & style != 0 }
    }
}

impl Page for Pane {
    fn length(&self) -> Result<usize, String> {
        self.send(WM_GETTEXTLENGTH, 0, 0)
    }

    fn read(&self) -> Result<Vec<u16>, String> {
        // The length may be an overestimate, never less. One more is for the end mark.
        let length = self.length()?.min(retype::MOST * 2);
        let mut text = vec![0u16; length + 1];
        let copied = self.send(WM_GETTEXT, text.len(), text.as_mut_ptr() as isize)?;
        text.truncate(copied);
        // A text with a zero in it would end early.
        if text.contains(&0) || !retype::is_whole(&text, length) {
            return Err("Windows didn't hand over all of the text.".into());
        }
        Ok(text)
    }

    fn cursor(&self) -> Result<usize, String> {
        if self.scintilla {
            return self.send(SCI_GETSELECTIONEND, 0, 0);
        }
        self.selection().map(|(_, end)| end)
    }

    fn end(&self) -> Result<usize, String> {
        if self.scintilla {
            return self.send(SCI_GETLENGTH, 0, 0);
        }
        // The person's cursor stays where it is.
        let (from, to) = self.selection()?;
        let end = self.go_to_end()?;
        self.send(EM_SETSEL, from, to as isize)?;
        Ok(end)
    }

    fn counting(&self) -> Counting {
        self.counting
    }

    fn remember(&self, mark: Mark) {
        let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
        *last = Some((self.handle.0 as usize, mark));
    }

    fn remembered(&self) -> Option<Mark> {
        let last = *LAST.lock().unwrap_or_else(PoisonError::into_inner);
        last.filter(|(handle, _)| *handle == self.handle.0 as usize).map(|(_, mark)| mark)
    }

    fn insert(&self, text: &[u16], tail: usize) -> Result<(), String> {
        let text: Vec<u16> = if self.scintilla {
            // Scintilla takes this message's text as UTF-8. Windows carries whole units
            // up to a zero one, so the bytes travel in pairs.
            let bytes = String::from_utf16(text).map_err(|_| "The text has a broken character.")?;
            let pair = |two: &[u8]| u16::from_le_bytes([two[0], two.get(1).copied().unwrap_or(0)]);
            bytes.as_bytes().chunks(2).map(pair).chain([0]).collect()
        } else {
            text.iter().copied().chain([0]).collect()
        };
        let end = self.go_to_end()?;
        if tail > 0 {
            let place = end.checked_sub(tail).ok_or("The text there became shorter.")?;
            self.select(place)?;
        }
        self.send(EM_REPLACESEL, 1, text.as_ptr() as isize).map(drop)
    }
}

/// The window's text area, if it is a good part of what the window shows. Search and
/// address boxes aren't.
fn text_area(window: &Seen) -> Option<Pane> {
    unsafe extern "system" fn add(handle: HWND, list: LPARAM) -> BOOL {
        // SAFETY: `list` is the vector that `text_area` passed in. It outlives the
        // enumeration, and nothing else uses it meanwhile.
        let list = unsafe { &mut *(list.0 as *mut Vec<HWND>) };
        list.push(handle);
        true.into()
    }
    let mut handles: Vec<HWND> = Vec::new();
    // SAFETY: see `add`. The result is documented as unused.
    let _ = unsafe {
        EnumChildWindows(Some(window.handle), Some(add), LPARAM(&raw mut handles as isize))
    };
    let pane = |handle| {
        let mut class = [0u16; 64];
        let mut place = RECT::default();
        // SAFETY: both pointers are live locals with their true size.
        let class = unsafe {
            if !IsWindowVisible(handle).as_bool() || GetWindowRect(handle, &raw mut place).is_err()
            {
                return None;
            }
            let length = usize::try_from(GetClassNameW(handle, &mut class)).unwrap_or(0);
            String::from_utf16_lossy(&class[..length]).to_lowercase()
        };
        let counting = match class.as_str() {
            "scintilla" => Counting::Bytes,
            // The oldest rich text area counts as a plain one does.
            "edit" | "richedit" => Counting::Units,
            _ => Counting::Joined,
        };
        let pane = Pane { handle, place, scintilla: class == "scintilla", counting };
        let plain =
            (class == "edit" || class.starts_with("richedit")) && pane.has_style(ES_MULTILINE);
        (pane.scintilla || plain).then_some(pane)
    };
    let largest = handles.into_iter().filter_map(pane).max_by_key(|pane| area(pane.place))?;
    (area(largest.place) * 5 >= area(window.place)).then_some(largest)
}

pub fn area(RECT { left, top, right, bottom }: RECT) -> i64 {
    i64::from(right - left) * i64::from(bottom - top)
}

struct Seen {
    handle: HWND,
    place: RECT,
    program: String,
}

/// How many of nine points spread over a place show this window, and how many show
/// others. JARVIS itself counts as neither: it was just asked.
fn points(window: HWND, RECT { left, top, right, bottom }: RECT) -> (usize, usize) {
    let (mut own, mut others) = (0, 0);
    for (column, row) in (1..=3).flat_map(|column| (1..=3).map(move |row| (column, row))) {
        let x = left + (right - left) / 4 * column;
        let y = top + (bottom - top) / 4 * row;
        let mut process = 0;
        // SAFETY: the pointer is a live local. Where there is no window, `front` is null.
        let (front, us) = unsafe {
            let front = GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT);
            GetWindowThreadProcessId(front, Some(&raw mut process));
            (front, GetCurrentProcessId())
        };
        if front == window {
            own += 1;
        } else if process != us {
            others += 1;
        }
    }
    (own, others)
}

/// Whether nothing seems to cover the window, JARVIS included.
pub fn is_in_front(window: HWND, place: RECT) -> bool {
    points(window, place).0 == 9
}

/// Whether the window is the ChatGPT or Claude app, or its title names one. In a remote
/// desktop the title is the only sign, so a window without one may be either.
pub fn is_an_assistant(window: HWND) -> bool {
    super::describe(window).is_none_or(|window| {
        let title = window.title.to_lowercase();
        ["chatgpt", "claude"].iter().any(|name| window.program == *name || title.contains(name))
    })
}

/// The windows that a person sees, without small ones and those that others hide.
fn in_view() -> Vec<Seen> {
    let place = |handle| {
        let mut place = RECT::default();
        // SAFETY: the pointer is a live local. A closed window makes the calls fail.
        let found =
            unsafe { !IsIconic(handle).as_bool() && GetWindowRect(handle, &raw mut place).is_ok() };
        (found && place.right - place.left >= 200 && place.bottom - place.top >= 150)
            .then_some(place)
    };
    windows()
        .into_iter()
        .filter_map(|window| {
            let place = place(window.handle)?;
            let program = window.program;
            let (own, others) = points(window.handle, place);
            (own > 0 && own >= others).then_some(Seen { handle: window.handle, place, program })
        })
        .collect()
}

/// The text of a source window if the window can tell it, and `None` if it can only be
/// seen.
fn text_of(window: &Seen) -> Result<Option<Vec<u16>>, String> {
    if let Some(pane) = text_area(window) {
        if pane.has_style(ES_PASSWORD) && !pane.scintilla {
            return Err("That is a password box, so I left it alone.".into());
        }
        return pane.read().map(Some);
    }
    if is_an_assistant(window.handle) {
        return Err("I don't read ChatGPT and Claude.".into());
    }
    let is_browser = retype::is_browser(&window.program);
    document::text_of(window.handle, is_browser)
}

/// The two windows in view, side by side.
struct Pair {
    source: Seen,
    target: Seen,
    /// Where the source is.
    from: Side,
}

impl Pair {
    fn find(from: Side) -> Result<Self, String> {
        let mut windows = in_view();
        let place = |window: &Seen| Place { left: window.place.left, right: window.place.right };
        let places: Vec<_> = windows.iter().map(place).collect();
        let names: Vec<_> = windows.iter().map(|window| window.program.clone()).collect();
        let (left, _) = retype::side_by_side(&places, &names)?;
        // There are exactly two.
        let first = windows.swap_remove(0);
        let second = windows.swap_remove(0);
        let (left, right) = if left == 0 { (first, second) } else { (second, first) };
        Ok(match from {
            Side::Left => Self { source: left, target: right, from },
            Side::Right => Self { source: right, target: left, from },
        })
    }

    fn swapped(self) -> Self {
        Self { source: self.target, target: self.source, from: self.from.other() }
    }
}

pub fn retype(from: Side, stop: &AtomicBool) -> Done {
    let _busy = only_one()?;
    let Pair { source, target, from } = Pair::find(from)?;
    let to = from.other();
    let Some(target) = text_area(&target) else {
        let to = to.name();
        return Err(format!(
            "I can type into Notepad and Notepad++, and the {to} window isn't one."
        ));
    };
    let read_only = if target.scintilla {
        if target.send(SCI_GETCODEPAGE, 0, 0)? != UTF_8 {
            return Err(
                "Set the Notepad++ file to UTF-8 in its Encoding menu, then ask again.".into()
            );
        }
        target.send(SCI_GETREADONLY, 0, 0)? != 0
    } else {
        target.has_style(ES_READONLY) || target.has_style(ES_PASSWORD)
    };
    if read_only {
        return Err(format!("The {} window doesn't allow typing.", to.name()));
    }
    // An earlier run may have been stopped. Then this goes on after its text. Any other
    // text stays, and typing begins at the cursor.
    let before = target.length()?;
    let exact = |done: Done| {
        done.map_err(|why| retype::stopped(&why, target.length().is_ok_and(|now| now > before)))
    };
    match text_of(&source)? {
        Some(text) => exact(retype::enter(&text, &target, to, stop)),
        None => {
            let is_browser = retype::is_browser(&source.program);
            screen::type_what_shows(source.handle, &target, from, is_browser, stop)
        }
    }
}

/// Compares what was typed with the window that it came from. Changes neither.
pub fn compare(from: Side, stop: &AtomicBool) -> Done {
    let _busy = only_one()?;
    let mut pair = Pair::find(from)?;
    if text_area(&pair.target).is_none() {
        pair = pair.swapped(); // What was typed is in a text area.
    }
    let Some(target) = text_area(&pair.target) else {
        return Err("I can check what was typed into Notepad or Notepad++, and neither window is \
                    one."
            .into());
    };
    if target.has_style(ES_PASSWORD) && !target.scintilla {
        return Err("That is a password box, so I left it alone.".into());
    }
    let to = pair.from.other();
    let typed = target.read()?;
    if typed.is_empty() {
        return Err(format!("The {} window has no text yet.", to.name()));
    }
    if let Some(text) = text_of(&pair.source)? {
        return retype::compare(&typed, &text, to);
    }
    let is_browser = retype::is_browser(&pair.source.program);
    screen::check_what_shows(pair.source.handle, &typed, pair.from, is_browser, stop)
}

fn only_one() -> Result<MutexGuard<'static, ()>, String> {
    match BUSY.try_lock() {
        Ok(guard) => Ok(guard),
        Err(TryLockError::Poisoned(guard)) => Ok(guard.into_inner()),
        Err(TryLockError::WouldBlock) => Err("I'm already typing out or checking a text.".into()),
    }
}
