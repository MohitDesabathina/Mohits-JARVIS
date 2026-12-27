//! The portable half of Mohit's JARVIS: what was asked, what is allowed, what
//! happened. Everything that touches the operating system sits behind
//! `engine::Desktop`, so this crate runs and is tested on any platform.

pub mod arithmetic;
pub mod engine;
pub mod intent;
pub mod process;
pub mod provider;
pub mod store;
