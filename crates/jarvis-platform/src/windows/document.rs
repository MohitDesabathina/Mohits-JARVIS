//! The text of a web page or document, through UI Automation, which is what screen
//! readers use. It includes what is scrolled out of sight.

use std::time::{Duration, Instant};

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Accessibility::{
    CUIAutomation8, IUIAutomation2, IUIAutomationElement, IUIAutomationTextPattern,
    IUIAutomationValuePattern, TreeScope_Descendants, UIA_ControlTypePropertyId,
    UIA_DocumentControlTypeId, UIA_TextPatternId, UIA_ValuePatternId,
};
use windows::core::Interface as _;

use super::told;
use crate::retype::{MOST, is_assistant_page};

/// Browsers begin to describe a page only once something asks, which takes a moment.
const WAKING: Duration = Duration::from_secs(10);
/// A page that has an address but no text by then is a picture.
const TEXTLESS: Duration = Duration::from_secs(2);
const ANSWER_MS: u32 = 60_000;
/// Stands for a picture or a box within the text.
const OBJECT: u16 = 0xFFFC;

/// `None` if the window describes no text, as when it shows only a picture.
/// A browser must also tell which page it shows.
pub fn text_of(window: HWND, is_browser: bool) -> Result<Option<Vec<u16>>, String> {
    // SAFETY: COM is running on this thread, and the objects stay on it.
    let automation: IUIAutomation2 =
        unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) }.map_err(told)?;
    // SAFETY: as above.
    unsafe { automation.SetTransactionTimeout(ANSWER_MS) }.map_err(told)?;
    let started = Instant::now();
    let mut knows_page = false;
    let mut known_since = None;
    loop {
        // A page that is still loading can fail or be empty.
        if let Ok(Some(document)) = &largest_document(&automation, window) {
            if let Ok(address) = address(document) {
                if is_assistant_page(&address) {
                    return Err("I don't read ChatGPT and Claude.".into());
                }
                knows_page = !address.is_empty();
            }
            let text = text(document).unwrap_or_default();
            if text.len() > MOST {
                return Err("That page is too long for me to type.".into());
            }
            let has_text = text.iter().any(|unit| !matches!(unit, 9..=13 | 32 | 160));
            if has_text && (knows_page || !is_browser) {
                return Ok(Some(text));
            }
            if knows_page && known_since.get_or_insert_with(Instant::now).elapsed() > TEXTLESS {
                return Ok(None);
            }
        } else if !is_browser && started.elapsed() > TEXTLESS / 4 {
            return Ok(None);
        }
        if started.elapsed() > WAKING {
            if is_browser && !knows_page {
                return Err(
                    "That browser doesn't say which page it shows, so I left it alone.".into()
                );
            }
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Whether a browser shows ChatGPT or Claude, or doesn't say what it shows.
pub fn may_show_assistant(window: HWND) -> bool {
    // SAFETY: as in `text_of`.
    let automation: windows::core::Result<IUIAutomation2> =
        unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) };
    let Ok(automation) = automation else { return true };
    let page = || {
        let address = address(&largest_document(&automation, window).ok()??).ok()?;
        (!address.is_empty()).then_some(address)
    };
    // It can fail for a moment while the page changes.
    let page = (0..3).find_map(|_| {
        page().or_else(|| {
            std::thread::sleep(Duration::from_millis(50));
            None
        })
    });
    page.is_none_or(|address| is_assistant_page(&address))
}

fn largest_document(
    automation: &IUIAutomation2,
    window: HWND,
) -> windows::core::Result<Option<IUIAutomationElement>> {
    // SAFETY: COM is running on this thread, and every object is a live local.
    unsafe {
        let root = automation.ElementFromHandle(window)?;
        let kind = UIA_DocumentControlTypeId.0.into();
        let is_document = automation.CreatePropertyCondition(UIA_ControlTypePropertyId, &kind)?;
        let found = root.FindAll(TreeScope_Descendants, &is_document)?;
        let mut largest = None;
        for index in 0..found.Length()? {
            let element = found.GetElement(index)?;
            let place = element.CurrentBoundingRectangle()?;
            let area = super::panes::area(place);
            if largest.as_ref().is_none_or(|(size, _)| area > *size) {
                largest = Some((area, element));
            }
        }
        Ok(largest.map(|(_, element)| element))
    }
}

/// A browser gives a page's address as its value.
fn address(document: &IUIAutomationElement) -> windows::core::Result<String> {
    // SAFETY: as in `largest_document`.
    let value = unsafe {
        document
            .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)?
            .CurrentValue()?
    };
    Ok(value.to_string())
}

fn text(document: &IUIAutomationElement) -> windows::core::Result<Vec<u16>> {
    // SAFETY: as in `largest_document`.
    let text = unsafe {
        let pattern = document.GetCurrentPattern(UIA_TextPatternId)?;
        let pattern: IUIAutomationTextPattern = pattern.cast()?;
        pattern.DocumentRange()?.GetText(MOST as i32 + 1)?
    };
    Ok(text.iter().copied().filter(|unit| ![0, OBJECT].contains(unit)).collect())
}
