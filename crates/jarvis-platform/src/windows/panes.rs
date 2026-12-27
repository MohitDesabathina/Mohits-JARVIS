//! The text areas of the windows on the screen, read and filled with the messages
//! that Windows defines for them. No clipboard, screenshots or simulated keys.

use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, TryLockError};
use std::time::Duration;

use jarvis_core::retype::Side;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::UI::Controls::{EM_REPLACESEL, EM_SETSEL};
use windows::Win32::UI::WindowsAndMessaging::{
    ES_MULTILINE, ES_PASSWORD, ES_READONLY, EnumChildWindows, GA_ROOT, GWL_STYLE, GetAncestor,
    GetClassNameW, GetWindowLongW, GetWindowRect, IsIconic, IsWindowVisible, SMTO_NORMAL,
    SendMessageTimeoutW, WM_GETTEXT, WM_GETTEXTLENGTH, WindowFromPoint,
};
use windows::core::BOOL;

use super::{Done, windows};
use crate::retype::{self, Page, Place};

/// For one message. Windows waits inside it while the app takes in a whole block.
const PATIENCE: Duration = Duration::from_secs(60);

/// One at a time, so two requests can't mix their text in one window.
static BUSY: Mutex<()> = Mutex::new(());

struct Pane {
    handle: HWND,
    place: RECT,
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
        if copied == 0 && length > 0 || text.contains(&0) {
            return Err("Windows didn't hand over all of the text.".into());
        }
        Ok(text)
    }

    fn append(&self, text: &[u16]) -> Result<(), String> {
        let text: Vec<u16> = text.iter().copied().chain([0]).collect();
        let end = i32::MAX as usize; // Past the end means at the end.
        self.send(EM_SETSEL, end, end as isize)?;
        self.send(EM_REPLACESEL, 1, text.as_ptr() as isize).map(drop)
    }
}

/// Whether any of nine points spread over the place shows this window, so a window
/// that others hide doesn't count.
fn in_view(window: HWND, place: RECT) -> bool {
    let RECT { left, top, right, bottom } = place;
    (1..=3).any(|column| {
        (1..=3).any(|row| {
            let x = left + (right - left) / 4 * column;
            let y = top + (bottom - top) / 4 * row;
            // SAFETY: takes no pointers. Where there is no window, the result is null.
            unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) == window }
        })
    })
}

/// The largest text area that a person can see in a window.
fn text_area(window: HWND) -> Option<Pane> {
    unsafe extern "system" fn add(handle: HWND, list: LPARAM) -> BOOL {
        // SAFETY: `list` is the vector that `text_area` passed in. It outlives the
        // enumeration, and nothing else uses it meanwhile.
        let list = unsafe { &mut *(list.0 as *mut Vec<HWND>) };
        list.push(handle);
        true.into()
    }
    let mut handles: Vec<HWND> = Vec::new();
    // SAFETY: see `add`. The result is documented as unused.
    let _ = unsafe { EnumChildWindows(Some(window), Some(add), LPARAM(&raw mut handles as isize)) };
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
        let pane = Pane { handle, place };
        // Search and address boxes have one line, and aren't places for a text.
        ((class == "edit" || class.starts_with("richedit"))
            && pane.has_style(ES_MULTILINE)
            && in_view(window, place))
        .then_some(pane)
    };
    let area = |pane: &Pane| {
        let RECT { left, top, right, bottom } = pane.place;
        i64::from(right - left) * i64::from(bottom - top)
    };
    handles.into_iter().filter_map(pane).max_by_key(area)
}

pub fn retype(from: Side, stop: &AtomicBool) -> Done {
    let _busy = match BUSY.try_lock() {
        Ok(guard) => guard,
        Err(TryLockError::Poisoned(guard)) => guard.into_inner(),
        Err(TryLockError::WouldBlock) => return Err("I'm already typing out a text.".into()),
    };
    // SAFETY: takes no pointers.
    let shown = |handle| !unsafe { IsIconic(handle) }.as_bool();
    let panes: Vec<_> = windows()
        .into_iter()
        .filter(|window| shown(window.handle))
        .filter_map(|window| text_area(window.handle))
        .collect();
    let places: Vec<_> =
        panes.iter().map(|pane| Place { left: pane.place.left, right: pane.place.right }).collect();
    let (left, right) = retype::side_by_side(&places)?;
    let (left, right) = (&panes[left], &panes[right]);
    let (source, target) = match from {
        Side::Left => (left, right),
        Side::Right => (right, left),
    };
    if source.has_style(ES_PASSWORD) || target.has_style(ES_PASSWORD) {
        return Err("One of those is a password box, so I left both alone.".into());
    }
    if target.has_style(ES_READONLY) {
        return Err(format!("The {} window doesn't allow typing.", from.other().name()));
    }
    retype::retype(source, target, from.other(), stop)
}
