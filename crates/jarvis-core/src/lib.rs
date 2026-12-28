//! The portable half of Mohit's JARVIS: what was asked, what is allowed, what
//! happened. Everything that touches the operating system sits behind
//! `engine::Desktop`, so this crate runs and is tested on any platform.

pub mod arithmetic;
pub mod engine;
mod indic;
pub mod intent;
pub mod retype;
pub mod store;
