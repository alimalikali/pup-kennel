//! Saved projects, and the rules that turn raw facts from the kernel into what a person sees.
//!
//! The crate has no knowledge of `/proc`, netlink or systemd. It asks for those facts through the
//! traits in [`traits`], so every rule can be tested without a running system.

pub mod autostart;
pub mod detect;
pub mod engine;
pub mod import;
pub mod model;
pub mod paths;
pub mod rules;
pub mod store;
pub mod traits;
pub mod words;

#[cfg(any(test, feature = "testing"))]
pub mod testing;

pub use model::*;
