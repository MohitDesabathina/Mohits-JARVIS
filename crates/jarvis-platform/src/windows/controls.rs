//! Finds and uses the buttons and fields of one window through UI Automation, as screen
//! readers do. It never moves the mouse or sends keys, so it can't hit another window.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use jarvis_core::engine::plain_title;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Accessibility::{
    CUIAutomation8, ExpandCollapseState_Expanded, IUIAutomation2, IUIAutomationElement,
    IUIAutomationExpandCollapsePattern, IUIAutomationInvokePattern, IUIAutomationScrollPattern,
    IUIAutomationSelectionItemPattern, IUIAutomationTogglePattern, IUIAutomationValuePattern,
    ScrollAmount_LargeDecrement, ScrollAmount_LargeIncrement, ScrollAmount_NoAmount,
    ToggleState_On, TreeScope_Descendants, UIA_ButtonControlTypeId, UIA_CONTROLTYPE_ID,
    UIA_CheckBoxControlTypeId, UIA_ComboBoxControlTypeId, UIA_ControlTypePropertyId,
    UIA_DocumentControlTypeId, UIA_EditControlTypeId, UIA_ExpandCollapsePatternId,
    UIA_HyperlinkControlTypeId, UIA_InvokePatternId, UIA_IsEnabledPropertyId,
    UIA_IsOffscreenPropertyId, UIA_IsPasswordPropertyId, UIA_ListItemControlTypeId,
    UIA_MenuItemControlTypeId, UIA_NamePropertyId, UIA_RadioButtonControlTypeId,
    UIA_ScrollPatternId, UIA_SelectionItemPatternId, UIA_SplitButtonControlTypeId,
    UIA_TabItemControlTypeId, UIA_TogglePatternId, UIA_ValuePatternId,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, IsIconic};
use windows::core::{BSTR, Interface};

use super::{Done, Window, describe, document, panes, told, windows, windows_of};
use crate::controls::{is_off_limits, is_secret, pick};
use crate::retype::is_browser;

/// For one question to an app. An app that hangs must not hold JARVIS.
const ANSWER_MS: u32 = 10_000;
/// How long to look for a change afterwards.
const EFFECT: Duration = Duration::from_secs(3);
/// A window with more is a web page or list that would take too long to look through.
const MOST: i32 = 5_000;
const LISTED: usize = 30;

const PRESSABLE: [UIA_CONTROLTYPE_ID; 9] = [
    UIA_ButtonControlTypeId, UIA_SplitButtonControlTypeId, UIA_HyperlinkControlTypeId,
    UIA_MenuItemControlTypeId, UIA_TabItemControlTypeId, UIA_CheckBoxControlTypeId,
    UIA_RadioButtonControlTypeId, UIA_ListItemControlTypeId, UIA_ComboBoxControlTypeId,
];
const FIELDS: [UIA_CONTROLTYPE_ID; 3] =
    [UIA_EditControlTypeId, UIA_DocumentControlTypeId, UIA_ComboBoxControlTypeId];

/// One at a time, so that a change seen afterwards is this request's own.
static BUSY: Mutex<()> = Mutex::new(());

struct Control {
    element: IUIAutomationElement,
    name: String,
    kind: UIA_CONTROLTYPE_ID,
    is_password: bool,
}

/// One window of the app, and what is needed to notice that something else happened to it.
struct Place {
    automation: IUIAutomation2,
    window: Window,
    app: String,
    last_input: u32,
}

/// When the person last touched the mouse or keyboard, in ticks.
fn last_input() -> u32 {
    let mut info =
        LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, ..Default::default() };
    // SAFETY: the pointer is a live local that says its own size. On failure it stays 0.
    let _ = unsafe { GetLastInputInfo(&raw mut info) };
    info.dwTime
}

impl Place {
    fn new(app: &str) -> Result<Self, String> {
        let last_input = last_input();
        // SAFETY: takes no pointers.
        let is_shown = |window: &Window| !unsafe { IsIconic(window.handle) }.as_bool();
        let open = windows_of(app);
        let is_open = !open.is_empty();
        let mut shown: Vec<_> = open.into_iter().filter(is_shown).collect();
        let window = match (shown.pop(), shown.is_empty()) {
            (Some(window), true) => window,
            (Some(_), false) => {
                return Err(format!(
                    "{app} has {} windows open, and I can't tell which one you mean. Minimize \
                     the others.",
                    shown.len() + 1
                ));
            }
            (None, _) if is_open => {
                return Err(format!("{app} is minimized. Say \"switch to {app}\" first."));
            }
            (None, _) => return Err(format!("I can't see an open window for \"{app}\".")),
        };
        if is_off_limits(&window.program) {
            return Err(format!("For safety, I don't press or type anything in {app}."));
        }
        if panes::is_an_assistant(window.handle)
            || is_browser(&window.program) && document::may_show_assistant(window.handle)
        {
            return Err("I don't use ChatGPT and Claude for you, only open them.".into());
        }
        // SAFETY: COM is running on this thread, and the objects stay on it.
        let automation = unsafe {
            let automation: IUIAutomation2 =
                CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).map_err(told)?;
            automation.SetConnectionTimeout(ANSWER_MS).map_err(told)?;
            automation.SetTransactionTimeout(ANSWER_MS).map_err(told)?;
            automation
        };
        Ok(Self { automation, window, app: app.into(), last_input })
    }

    /// Every enabled control that is in view, asked for in one go.
    fn controls(&self) -> windows::core::Result<Vec<Control>> {
        let mut found = Vec::new();
        // SAFETY: every object is live and belongs to this thread.
        unsafe {
            let root = self.automation.ElementFromHandle(self.window.handle)?;
            let request = self.automation.CreateCacheRequest()?;
            for property in [
                UIA_NamePropertyId, UIA_ControlTypePropertyId, UIA_IsPasswordPropertyId,
                UIA_IsEnabledPropertyId, UIA_IsOffscreenPropertyId,
            ] {
                request.AddProperty(property)?;
            }
            let all = self.automation.ControlViewCondition()?;
            let all = root.FindAllBuildCache(TreeScope_Descendants, &all, &request)?;
            for index in 0..all.Length()?.min(MOST) {
                let element = all.GetElement(index)?;
                if !element.CachedIsEnabled()?.as_bool() || element.CachedIsOffscreen()?.as_bool() {
                    continue;
                }
                found.push(Control {
                    name: element.CachedName()?.to_string(),
                    kind: element.CachedControlType()?,
                    is_password: element.CachedIsPassword()?.as_bool(),
                    element,
                });
            }
        }
        Ok(found)
    }

    fn of_kind(&self, kinds: &[UIA_CONTROLTYPE_ID]) -> Result<Vec<Control>, String> {
        let mut controls = self.controls().map_err(silent)?;
        controls.retain(|control| kinds.contains(&control.kind));
        Ok(controls)
    }

    /// The last look before something changes: the same window of the same app, the same
    /// control, and nobody else at work in it.
    fn check(&self, control: &Control, stop: &AtomicBool) -> Result<(), String> {
        let is_same = describe(self.window.handle).is_some_and(|now| {
            now.program == self.window.program && now.title == self.window.title
        });
        // SAFETY: the element is live and belongs to this thread.
        let is_ready = unsafe {
            control.element.CurrentName().is_ok_and(|name| name == control.name.as_str())
                && control.element.CurrentIsEnabled().is_ok_and(|enabled| enabled.as_bool())
                && control.element.CurrentIsPassword().is_ok_and(|secret| !secret.as_bool())
        };
        if !is_same || !is_ready {
            return Err(format!("{} changed while I was looking, so I did nothing.", self.app));
        }
        // SAFETY: takes nothing and returns a handle that is only compared.
        let is_in_front = unsafe { GetForegroundWindow() } == self.window.handle;
        if is_in_front && last_input() != self.last_input {
            return Err(format!("You are using {} yourself, so I did nothing.", self.app));
        }
        if stop.load(Ordering::SeqCst) {
            return Err("Stopped before I did anything.".into());
        }
        Ok(())
    }

    /// What shows: the app's windows, and this window's controls.
    fn sight(&self) -> (Vec<(HWND, String)>, Option<Vec<String>>) {
        let mut all = windows();
        all.retain(|window| window.program == self.window.program);
        let all = all.into_iter().map(|window| (window.handle, window.title)).collect();
        let names = self.controls().ok();
        (all, names.map(|all| all.into_iter().map(|control| control.name).collect()))
    }
}

fn silent(error: windows::core::Error) -> String {
    format!("That window doesn't answer me. {}", told(error))
}

fn pattern<T: Interface>(
    control: &Control,
    id: windows::Win32::UI::Accessibility::UIA_PATTERN_ID,
) -> Option<T> {
    // SAFETY: callers pair the interface with its own identifier, and the element is live.
    unsafe { control.element.GetCurrentPatternAs(id) }.ok()
}

/// Whether a check box is on, or an option is chosen. `None` for a plain button.
fn state(control: &Control) -> Option<bool> {
    // SAFETY: the patterns are live and belong to this thread.
    unsafe {
        if let Some(toggle) = pattern::<IUIAutomationTogglePattern>(control, UIA_TogglePatternId) {
            return Some(toggle.CurrentToggleState().ok()? == ToggleState_On);
        }
        let item: IUIAutomationSelectionItemPattern = pattern(control, UIA_SelectionItemPatternId)?;
        Some(item.CurrentIsSelected().ok()?.as_bool())
    }
}

/// Uses a control once, in the way that it offers. Never twice: a second try could repeat
/// what the first one did.
fn use_once(control: &Control) -> Result<(), String> {
    // SAFETY: the patterns are live and belong to this thread.
    let used = unsafe {
        if let Some(it) = pattern::<IUIAutomationInvokePattern>(control, UIA_InvokePatternId) {
            it.Invoke()
        } else if let Some(it) = pattern::<IUIAutomationTogglePattern>(control, UIA_TogglePatternId)
        {
            it.Toggle()
        } else if let Some(it) =
            pattern::<IUIAutomationSelectionItemPattern>(control, UIA_SelectionItemPatternId)
        {
            it.Select()
        } else if let Some(it) =
            pattern::<IUIAutomationExpandCollapsePattern>(control, UIA_ExpandCollapsePatternId)
        {
            if it.CurrentExpandCollapseState().map_err(told)? == ExpandCollapseState_Expanded {
                it.Collapse()
            } else {
                it.Expand()
            }
        } else {
            return Err(format!("\"{}\" can't be pressed this way.", plain_title(&control.name)));
        }
    };
    used.map_err(|error| {
        format!(
            "I pressed \"{}\", but the app didn't confirm it, so please look. I won't press it \
             again. {}",
            plain_title(&control.name),
            told(error)
        )
    })
}

fn wait(limit: Duration, mut is_done: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while !is_done() {
        if start.elapsed() >= limit {
            return false;
        }
        thread::sleep(Duration::from_millis(100));
    }
    true
}

pub fn press(name: &str, app: &str, stop: &AtomicBool) -> Done {
    let _busy = BUSY.lock().unwrap_or_else(PoisonError::into_inner);
    let place = Place::new(app)?;
    let controls = place.of_kind(&PRESSABLE)?;
    let names: Vec<_> = controls.iter().map(|control| control.name.clone()).collect();
    let control = &controls[pick(name, &names)?];
    let shown = plain_title(&control.name);
    let state_before = state(control);
    let before = place.sight();
    place.check(control, stop)?;
    use_once(control)?;
    if let Some(was) = state_before {
        let mut is = was;
        let changed = wait(EFFECT, || {
            is = state(control).unwrap_or(was);
            is != was
        });
        if changed {
            return Ok(format!("\"{shown}\" is {} in {app}.", if is { "on" } else { "off" }));
        }
        if was && control.kind != UIA_CheckBoxControlTypeId {
            return Ok(format!("\"{shown}\" was already chosen in {app}."));
        }
    }
    Ok(if wait(EFFECT, || place.sight() != before) {
        format!("I pressed \"{shown}\" in {app}, and its window changed.")
    } else {
        format!("I pressed \"{shown}\" in {app}, but I can't see that anything changed.")
    })
}

/// Enters text in an empty field, and reads it back.
pub fn enter(text: &str, field: &str, app: &str, stop: &AtomicBool) -> Done {
    let _busy = BUSY.lock().unwrap_or_else(PoisonError::into_inner);
    if is_secret(field) {
        return Err("I leave passwords and other secrets to you.".into());
    }
    let place = Place::new(app)?;
    let mut fields = place.of_kind(&FIELDS)?;
    let writes = |control: &Control| {
        let value: Option<IUIAutomationValuePattern> = pattern(control, UIA_ValuePatternId);
        // SAFETY: the pattern is live and belongs to this thread.
        value.is_some_and(|v| unsafe { v.CurrentIsReadOnly() }.is_ok_and(|no| !no.as_bool()))
    };
    // A password field's content is never even asked for.
    fields.retain(|control| !control.is_password && !is_secret(&control.name) && writes(control));
    let control = if field.is_empty() {
        match &fields[..] {
            [only] => only,
            [] => return Err(format!("I can't find a field in {app} that I may type in.")),
            several => {
                let names: Vec<_> =
                    several.iter().map(|f| format!("\"{}\"", plain_title(&f.name))).collect();
                return Err(format!("Which field in {app}: {}?", names.join(", ")));
            }
        }
    } else {
        let names: Vec<_> = fields.iter().map(|control| control.name.clone()).collect();
        &fields[pick(field, &names)?]
    };
    let value: IUIAutomationValuePattern =
        pattern(control, UIA_ValuePatternId).ok_or("That field doesn't take text.")?;
    // SAFETY: the pattern is live and belongs to this thread.
    let read = || unsafe { value.CurrentValue() }.map(|text| text.to_string());
    if !read().map_err(silent)?.trim().is_empty() {
        return Err("That field already has text, and I don't write over it.".into());
    }
    place.check(control, stop)?;
    // SAFETY: as above, and the string outlives the call.
    unsafe { value.SetValue(&BSTR::from(text)) }.map_err(|error| {
        format!("The app didn't confirm the text, so please look. {}", told(error))
    })?;
    let same = |found: &str| found.replace("\r\n", "\n").replace('\r', "\n").trim_end() == text;
    if wait(EFFECT, || read().is_ok_and(|found| same(&found))) {
        Ok(format!("I typed it in {app}. Nothing was sent."))
    } else {
        Err(format!("I typed in {app}, but the field shows something else. Please look."))
    }
}

pub fn scroll(app: &str, down: bool, stop: &AtomicBool) -> Done {
    let _busy = BUSY.lock().unwrap_or_else(PoisonError::into_inner);
    let place = Place::new(app)?;
    let area = |control: &Control| {
        // SAFETY: the element is live and belongs to this thread.
        unsafe { control.element.CurrentBoundingRectangle() }.map_or(0, panes::area)
    };
    let largest = place.controls().map_err(silent)?.into_iter().filter_map(|control| {
        let scroll: IUIAutomationScrollPattern = pattern(&control, UIA_ScrollPatternId)?;
        // SAFETY: the pattern is live and belongs to this thread.
        unsafe { scroll.CurrentVerticallyScrollable() }
            .ok()?
            .as_bool()
            .then(|| (area(&control), control, scroll))
    });
    let Some((_, control, scroll)) = largest.max_by_key(|(area, ..)| *area) else {
        return Err(format!("I can't find anything to scroll in {app}."));
    };
    place.check(&control, stop)?;
    // SAFETY: the pattern is live and belongs to this thread.
    let at = || unsafe { scroll.CurrentVerticalScrollPercent() }.unwrap_or(-1.0);
    let before = at();
    let amount = if down { ScrollAmount_LargeIncrement } else { ScrollAmount_LargeDecrement };
    // SAFETY: as above.
    unsafe { scroll.Scroll(ScrollAmount_NoAmount, amount) }.map_err(told)?;
    if wait(Duration::from_secs(1), || (at() - before).abs() > f64::EPSILON) {
        Ok(format!("I scrolled {} in {app}.", if down { "down" } else { "up" }))
    } else {
        Ok(format!("{app} is already at the {}.", if down { "end" } else { "top" }))
    }
}

/// The names of what can be pressed and filled in.
pub fn list(app: &str) -> Result<Vec<String>, String> {
    let place = Place::new(app)?;
    let mut names: Vec<_> = place
        .controls()
        .map_err(silent)?
        .into_iter()
        .filter(|control| PRESSABLE.contains(&control.kind) || FIELDS.contains(&control.kind))
        .map(|control| control.name.trim().to_string())
        .filter(|name| !name.is_empty())
        .collect();
    let mut seen = std::collections::HashSet::new();
    names.retain(|name| seen.insert(name.clone()));
    names.truncate(LISTED);
    Ok(names)
}
