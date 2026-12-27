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
use crate::retype::MOST;

/// Browsers begin to describe a page only once something asks, which takes a moment.
const WAKING: Duration = Duration::from_secs(5);
const ANSWER_MS: u32 = 60_000;
/// Stands for a picture or a box within the text.
const OBJECT: u16 = 0xFFFC;

/// `None` if the window describes no text, as when it shows only a picture.
pub fn text_of(window: HWND) -> Result<Option<Vec<u16>>, String> {
    // SAFETY: COM is running on this thread, and the objects stay on it.
    let automation: IUIAutomation2 =
        unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) }.map_err(told)?;
    // SAFETY: as above.
    unsafe { automation.SetTransactionTimeout(ANSWER_MS) }.map_err(told)?;
    let started = Instant::now();
    loop {
        // A page that is still loading can fail or be empty.
        let found = largest_document(&automation, window);
        if let Ok(Some(document)) = &found {
            if is_an_assistant(document) {
                return Err("I don't read ChatGPT and Claude.".into());
            }
            let text = text(document).map_err(told)?;
            if text.len() > MOST {
                return Err("That page is too long for me to type.".into());
            }
            if text.iter().any(|unit| !matches!(unit, 9..=13 | 32 | 160)) {
                return Ok(Some(text));
            }
        }
        if started.elapsed() > WAKING {
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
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

/// JARVIS never reads the pages of ChatGPT and Claude. A browser gives a page's address
/// as its value.
fn is_an_assistant(document: &IUIAutomationElement) -> bool {
    // SAFETY: as in `largest_document`.
    let address = unsafe {
        document
            .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
            .and_then(|value| value.CurrentValue())
    };
    address.is_ok_and(|address| crate::retype::is_assistant_page(&address.to_string()))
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
