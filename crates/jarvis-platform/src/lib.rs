//! Carries out [`Action`]s on the computer and reports what it then observed.

mod awake;
mod controls;
mod escape;
mod follow;
mod letters;
mod names;
mod picture;
mod retype;
#[cfg(windows)]
mod windows;

use std::sync::atomic::AtomicBool;

pub use awake::Awake;
pub use escape::{EscapeTwice, is_escape_down};
use jarvis_core::engine::{Desktop, OpenWindow};
use jarvis_core::intent::Action;

/// Whether this many megabytes of memory are free. Yes where the system isn't asked.
pub fn has_free_memory(megabytes: u64) -> bool {
    #[cfg(windows)]
    return windows::free_memory().is_none_or(|free| free >= megabytes);
    #[cfg(not(windows))]
    {
        let _ = megabytes;
        true
    }
}

/// A secret from the system's own store.
pub fn secret(name: &str) -> Option<String> {
    #[cfg(windows)]
    return windows::secrets::read(name);
    #[cfg(not(windows))]
    {
        let _ = name;
        None
    }
}

/// Saves a secret in the system's own store, or removes it.
pub fn set_secret(name: &str, secret: Option<&str>) -> Result<(), String> {
    #[cfg(windows)]
    return windows::secrets::write(name, secret);
    #[cfg(not(windows))]
    {
        let _ = (name, secret);
        Err("I can't keep a key safely on this system yet.".into())
    }
}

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
    fn open_windows(&self, app: Option<&str>) -> Result<Vec<OpenWindow>, String> {
        Ok(windows::open_windows(app))
    }

    #[cfg(not(windows))]
    fn open_windows(&self, _: Option<&str>) -> Result<Vec<OpenWindow>, String> {
        Err("I can't see which windows are open on this system yet.".into())
    }

    #[cfg(windows)]
    fn controls(&self, app: &str) -> Result<Vec<String>, String> {
        windows::controls_of(app)
    }

    #[cfg(not(windows))]
    fn controls(&self, _: &str) -> Result<Vec<String>, String> {
        Err("I can't see into other apps on this system yet.".into())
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
