//! Carries out [`Action`]s on the computer and reports what it then observed.

mod awake;
mod letters;
mod names;
mod picture;
mod retype;
#[cfg(windows)]
mod windows;

use std::sync::atomic::AtomicBool;

pub use awake::Awake;
use jarvis_core::engine::Desktop;
use jarvis_core::intent::Action;

pub struct ThisComputer;

impl Desktop for ThisComputer {
    #[cfg(windows)]
    fn run(&self, action: &Action, stop: &AtomicBool) -> Result<String, String> {
        windows::run(action, stop)
    }

    #[cfg(not(windows))]
    fn run(&self, action: &Action, _: &AtomicBool) -> Result<String, String> {
        Err(format!("I can't do this on this system yet: {}.", action.describe()))
    }

    #[cfg(windows)]
    fn app_called(&self, name: &str) -> Option<String> {
        windows::app_called(name)
    }

    #[cfg(not(windows))]
    fn app_called(&self, _: &str) -> Option<String> {
        None
    }
}
