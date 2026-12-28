//! Finds and uses the buttons and fields of one window through UI Automation, as screen
//! readers do. It never moves the mouse or sends keys, so it can't hit another window.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, TryLockError};
use std::thread;
use std::time::{Duration, Instant};

use jarvis_core::engine::plain_title;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Accessibility::{
    CUIAutomation8, ExpandCollapseState_Expanded, IUIAutomation2, IUIAutomationElement,
    IUIAutomationExpandCollapsePattern, IUIAutomationInvokePattern, IUIAutomationScrollPattern,
    IUIAutomationSelectionItemPattern, IUIAutomationTogglePattern, IUIAutomationValuePattern,
    ScrollAmount_LargeDecrement, ScrollAmount_LargeIncrement, ScrollAmount_NoAmount,
    ToggleState_Off, ToggleState_On, TreeScope_Descendants, UIA_BoundingRectanglePropertyId,
    UIA_ButtonControlTypeId, UIA_CONTROLTYPE_ID, UIA_CheckBoxControlTypeId,
    UIA_ComboBoxControlTypeId, UIA_ControlTypePropertyId, UIA_DocumentControlTypeId,
    UIA_EditControlTypeId, UIA_ExpandCollapsePatternId, UIA_FrameworkIdPropertyId,
    UIA_HyperlinkControlTypeId, UIA_InvokePatternId, UIA_IsEnabledPropertyId,
    UIA_IsOffscreenPropertyId, UIA_IsPasswordPropertyId, UIA_IsValuePatternAvailablePropertyId,
    UIA_ListItemControlTypeId, UIA_MenuItemControlTypeId, UIA_NamePropertyId, UIA_PATTERN_ID,
    UIA_PROPERTY_ID, UIA_RadioButtonControlTypeId, UIA_ScrollPatternId,
    UIA_ScrollVerticallyScrollablePropertyId, UIA_SelectionItemPatternId,
    UIA_SplitButtonControlTypeId, UIA_TabItemControlTypeId, UIA_TogglePatternId,
    UIA_ValueIsReadOnlyPropertyId, UIA_ValuePatternId,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::WindowsAndMessaging::{
    GA_ROOTOWNER, GetAncestor, GetForegroundWindow, IsIconic,
};
use windows::core::{BSTR, Interface};

use super::{Done, Window, describe, panes, told, windows, windows_of};
use crate::controls::{
    has_changed, is_off_limits, is_secret, may_write, pick, refused_pages, scrolled,
};
use crate::retype::is_browser;

/// For one question to an app. An app that hangs must not hold JARVIS.
const ANSWER_MS: u32 = 10_000;
/// A browser describes its page only once something asks, which takes a moment.
const WAKING: Duration = Duration::from_secs(5);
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
    /// Whether it takes text now.
    writes: bool,
    scrolls: bool,
    area: i64,
}

/// One window of the app, and what is needed to notice that something else happened to it.
struct Place {
    automation: IUIAutomation2,
    window: Window,
    app: String,
    last_input: u32,
}

/// Waits for the request before, unless this one is stopped.
fn take_turn(stop: &AtomicBool) -> Result<MutexGuard<'static, ()>, String> {
    loop {
        match BUSY.try_lock() {
            Ok(guard) => return Ok(guard),
            Err(TryLockError::Poisoned(guard)) => return Ok(guard.into_inner()),
            Err(TryLockError::WouldBlock) => {}
        }
        if stop.load(Ordering::SeqCst) {
            return Err(STOPPED.into());
        }
        thread::sleep(Duration::from_millis(50));
    }
}

const STOPPED: &str = "Stopped before I did anything.";

/// When the person last touched the mouse or keyboard, in ticks.
fn last_input() -> Result<u32, String> {
    let mut info =
        LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, ..Default::default() };
    // SAFETY: the pointer is a live local that says its own size.
    if unsafe { GetLastInputInfo(&raw mut info) }.as_bool() {
        Ok(info.dwTime)
    } else {
        Err("I can't tell whether you are using the computer, so I did nothing.".into())
    }
}

impl Place {
    fn new(app: &str) -> Result<Self, String> {
        let last_input = last_input()?;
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
        if panes::is_an_assistant(window.handle) {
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
        let place = Self { automation, window, app: app.into(), last_input };
        if is_browser(&place.window.program) {
            wait(WAKING, || place.controls().is_ok()); // If it never is, the next look says why.
        }
        Ok(place)
    }

    /// Every enabled control that is in view, asked for in one go. An error if the window
    /// shows ChatGPT or Claude anywhere, or too much to look through.
    fn controls(&self) -> Result<Vec<Control>, String> {
        let (controls, pages) = self.read().map_err(silent)??;
        match refused_pages(&pages, is_browser(&self.window.program)) {
            Some(why) => Err(why.into()),
            None => Ok(controls),
        }
    }

    /// The controls, and the addresses of the web pages.
    #[allow(clippy::type_complexity)]
    fn read(&self) -> windows::core::Result<Result<(Vec<Control>, Vec<String>), String>> {
        let (mut found, mut pages) = (Vec::new(), Vec::new());
        // SAFETY: every object is live and belongs to this thread.
        unsafe {
            let root = self.automation.ElementFromHandle(self.window.handle)?;
            let request = self.automation.CreateCacheRequest()?;
            for property in [
                UIA_NamePropertyId, UIA_ControlTypePropertyId, UIA_IsPasswordPropertyId,
                UIA_IsEnabledPropertyId, UIA_IsOffscreenPropertyId, UIA_FrameworkIdPropertyId,
                UIA_BoundingRectanglePropertyId, UIA_IsValuePatternAvailablePropertyId,
                UIA_ValueIsReadOnlyPropertyId, UIA_ScrollVerticallyScrollablePropertyId,
            ] {
                request.AddProperty(property)?;
            }
            let all = self.automation.ControlViewCondition()?;
            let all = root.FindAllBuildCache(TreeScope_Descendants, &all, &request)?;
            if all.Length()? > MOST {
                // A second control of the same name could be among the rest.
                return Ok(Err(format!("{} shows too much for me to be sure.", self.app)));
            }
            for index in 0..all.Length()? {
                let element = all.GetElement(index)?;
                let is = |property: UIA_PROPERTY_ID| {
                    let value = element.GetCachedPropertyValue(property);
                    value.is_ok_and(|value| bool::try_from(&value).unwrap_or(false))
                };
                let kind = element.CachedControlType()?;
                let framework = element.CachedFrameworkId()?.to_string();
                let is_web = ["Chrome", "Edge", "Gecko", "WebView"].contains(&framework.as_str());
                if kind == UIA_DocumentControlTypeId && is_web {
                    let page: windows::core::Result<IUIAutomationValuePattern> =
                        element.GetCurrentPatternAs(UIA_ValuePatternId);
                    let address = page.and_then(|page| page.CurrentValue());
                    pages.push(address.map(|text| text.to_string()).unwrap_or_default());
                }
                if !element.CachedIsEnabled()?.as_bool() || element.CachedIsOffscreen()?.as_bool() {
                    continue;
                }
                found.push(Control {
                    name: element.CachedName()?.to_string(),
                    kind,
                    is_password: element.CachedIsPassword()?.as_bool(),
                    writes: is(UIA_IsValuePatternAvailablePropertyId)
                        && !is(UIA_ValueIsReadOnlyPropertyId),
                    scrolls: is(UIA_ScrollVerticallyScrollablePropertyId),
                    area: panes::area(element.CachedBoundingRectangle()?),
                    element,
                });
            }
        }
        Ok(Ok((found, pages)))
    }

    fn of_kind(&self, kinds: &[UIA_CONTROLTYPE_ID]) -> Result<Vec<Control>, String> {
        let mut controls = self.controls()?;
        controls.retain(|control| kinds.contains(&control.kind));
        Ok(controls)
    }

    /// The last look before something changes: the same window of the same app, the same
    /// control, and nobody else at work in it.
    fn check(&self, control: &Control, stop: &AtomicBool) -> Result<(), String> {
        self.controls()?; // The page may be another one by now.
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
        // SAFETY: neither takes pointers, and the handle is only compared. A dialog's owner is
        // the window it belongs to.
        let front = unsafe { GetAncestor(GetForegroundWindow(), GA_ROOTOWNER) };
        if front == self.window.handle && last_input()? != self.last_input {
            return Err(format!("You are using {} yourself, so I did nothing.", self.app));
        }
        if stop.load(Ordering::SeqCst) {
            return Err(STOPPED.into());
        }
        Ok(())
    }

    /// What shows: the app's windows, and this window's controls. `None` if it can't tell.
    fn sight(&self) -> Option<Sight> {
        let mut all = windows();
        all.retain(|window| window.program == self.window.program);
        let all: Vec<_> =
            all.into_iter().map(|window| (window.handle.0 as usize, window.title)).collect();
        if !all.iter().any(|(handle, _)| *handle == self.window.handle.0 as usize) {
            return Some((all, Vec::new())); // It closed.
        }
        let names = self.controls().ok()?;
        Some((all, names.into_iter().map(|control| control.name).collect()))
    }
}

/// Windows with their titles, and names of controls.
type Sight = (Vec<(usize, String)>, Vec<String>);

fn silent(error: windows::core::Error) -> String {
    format!("That window doesn't answer me. {}", told(error))
}

fn pattern<T: Interface>(control: &Control, id: UIA_PATTERN_ID) -> Option<T> {
    // SAFETY: callers pair the interface with its own identifier, and the element is live.
    unsafe { control.element.GetCurrentPatternAs(id) }.ok()
}

/// The one way in which a control is used.
enum Way {
    Invoke(IUIAutomationInvokePattern),
    Toggle(IUIAutomationTogglePattern),
    Select(IUIAutomationSelectionItemPattern),
    Expand(IUIAutomationExpandCollapsePattern),
}

impl Way {
    fn of(control: &Control) -> Option<Self> {
        let toggle = || pattern(control, UIA_TogglePatternId).map(Self::Toggle);
        let select = || pattern(control, UIA_SelectionItemPatternId).map(Self::Select);
        let invoke = || pattern(control, UIA_InvokePatternId).map(Self::Invoke);
        let expand = || pattern(control, UIA_ExpandCollapsePatternId).map(Self::Expand);
        if control.kind == UIA_CheckBoxControlTypeId {
            toggle()
        } else if [UIA_RadioButtonControlTypeId, UIA_TabItemControlTypeId].contains(&control.kind) {
            select().or_else(invoke)
        } else {
            invoke().or_else(toggle).or_else(select).or_else(expand)
        }
    }

    /// Such as "on". `None` for a plain button, or if it can't tell.
    fn state(&self) -> Option<&'static str> {
        // SAFETY: the patterns are live and belong to this thread.
        unsafe {
            Some(match self {
                Self::Invoke(_) => return None,
                Self::Toggle(it) => match it.CurrentToggleState().ok()? {
                    state if state == ToggleState_On => "on",
                    state if state == ToggleState_Off => "off",
                    _ => "partly on",
                },
                Self::Select(it) => {
                    if it.CurrentIsSelected().ok()?.as_bool() {
                        CHOSEN
                    } else {
                        "not chosen"
                    }
                }
                Self::Expand(it) => {
                    let state = it.CurrentExpandCollapseState().ok()?;
                    if state == ExpandCollapseState_Expanded { "open" } else { "closed" }
                }
            })
        }
    }

    /// Never called twice: a second try could repeat what the first one did.
    fn take(&self) -> windows::core::Result<()> {
        // SAFETY: the patterns are live and belong to this thread.
        unsafe {
            match self {
                Self::Invoke(it) => it.Invoke(),
                Self::Toggle(it) => it.Toggle(),
                Self::Select(it) => it.Select(),
                Self::Expand(it) if self.state() == Some("open") => it.Collapse(),
                Self::Expand(it) => it.Expand(),
            }
        }
    }
}

const CHOSEN: &str = "chosen";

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
    let _busy = take_turn(stop)?;
    let place = Place::new(app)?;
    let controls = place.of_kind(&PRESSABLE)?;
    let names: Vec<_> = controls.iter().map(|control| control.name.clone()).collect();
    let control = &controls[pick(name, &names)?];
    let shown = plain_title(&control.name);
    let way = Way::of(control).ok_or_else(|| format!("\"{shown}\" can't be pressed this way."))?;
    let was = way.state();
    if was == Some(CHOSEN) {
        return Ok(format!("\"{shown}\" is already chosen in {app}."));
    }
    let before = place.sight();
    place.check(control, stop)?;
    way.take().map_err(|error| {
        format!(
            "I tried to press \"{shown}\", but the app didn't confirm it, so please look. I won't \
             press it again. {}",
            told(error)
        )
    })?;
    if was.is_some() {
        let mut is = None;
        if wait(EFFECT, || {
            is = way.state();
            is.is_some() && is != was
        }) {
            return Ok(format!("\"{shown}\" is {} in {app}.", is.unwrap_or_default()));
        }
    }
    let mut changed = None;
    wait(EFFECT, || {
        changed = has_changed(before.as_ref(), place.sight().as_ref());
        changed == Some(true)
    });
    Ok(match changed {
        Some(true) => format!("I pressed \"{shown}\" in {app}, and its window changed."),
        Some(false) => {
            format!("I pressed \"{shown}\" in {app}, but I can't see that anything changed.")
        }
        None => format!("I pressed \"{shown}\" in {app}, but I can't tell what it did."),
    })
}

/// Enters text in an empty field, or writes over one line of text, and reads it back.
pub fn enter(text: &str, field: &str, app: &str, replaces: bool, stop: &AtomicBool) -> Done {
    let _busy = take_turn(stop)?;
    if is_secret(field) {
        return Err("I leave passwords and other secrets to you.".into());
    }
    let place = Place::new(app)?;
    let mut fields = place.of_kind(&FIELDS)?;
    if replaces {
        fields.retain(|control| control.kind != UIA_DocumentControlTypeId);
    }
    // A password field's content is never even asked for.
    fields.retain(|control| !control.is_password && !is_secret(&control.name) && control.writes);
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
    let label = match plain_title(&control.name) {
        name if name.is_empty() => String::new(),
        name => format!(" in \"{name}\""),
    };
    let value: IUIAutomationValuePattern =
        pattern(control, UIA_ValuePatternId).ok_or("That field doesn't take text.")?;
    // SAFETY: the pattern is live and belongs to this thread.
    let read = || unsafe { value.CurrentValue() }.map(|text| text.to_string());
    let before = read().map_err(silent)?;
    may_write(&before, replaces)?;
    place.check(control, stop)?;
    if read().map_err(silent)? != before {
        return Err("That field changed while I was looking, so I did nothing.".into());
    }
    // SAFETY: as above, and the string outlives the call.
    unsafe { value.SetValue(&BSTR::from(text)) }.map_err(|error| {
        format!("The app didn't confirm the text, so please look. {}", told(error))
    })?;
    let same = |found: &str| found.replace("\r\n", "\n").replace('\r', "\n").trim_end() == text;
    if wait(EFFECT, || read().is_ok_and(|found| same(&found))) {
        Ok(format!("I typed it{label} in {app}. Nothing was sent."))
    } else {
        Err(format!("I typed in {app}, but the field shows something else. Please look."))
    }
}

pub fn scroll(app: &str, down: bool, stop: &AtomicBool) -> Done {
    let _busy = take_turn(stop)?;
    let place = Place::new(app)?;
    let mut all = place.controls()?;
    all.retain(|control| control.scrolls);
    let Some(control) = all.into_iter().max_by_key(|control| control.area) else {
        return Err(format!("I can't find anything to scroll in {app}."));
    };
    let scroll: IUIAutomationScrollPattern =
        pattern(&control, UIA_ScrollPatternId).ok_or("That window doesn't scroll any more.")?;
    place.check(&control, stop)?;
    // SAFETY: the pattern is live and belongs to this thread.
    let at = || unsafe { scroll.CurrentVerticalScrollPercent() }.ok().filter(|at| *at >= 0.0);
    let before = at();
    let amount = if down { ScrollAmount_LargeIncrement } else { ScrollAmount_LargeDecrement };
    // SAFETY: as above.
    unsafe { scroll.Scroll(ScrollAmount_NoAmount, amount) }.map_err(told)?;
    wait(Duration::from_secs(1), || at() != before);
    Ok(scrolled(app, before, at(), down))
}

/// The names of what can be pressed and filled in.
pub fn list(app: &str) -> Result<Vec<String>, String> {
    let place = Place::new(app)?;
    let mut names: Vec<_> = place
        .controls()?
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
