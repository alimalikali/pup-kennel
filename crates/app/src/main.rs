//! The Pup Kennel window.

#![allow(dead_code)] // Only while the parts are put together.

#[cfg(feature = "demo")]
mod demo;
mod messages;
mod present;
mod shell;
mod window;

#[allow(clippy::all, clippy::pedantic, clippy::unwrap_used, missing_docs)]
mod ui {
    slint::include_modules!();
}

use std::process::ExitCode;

fn main() -> ExitCode {
    #[cfg(feature = "demo")]
    if std::env::args().nth(1).as_deref() == Some("--demo") {
        return demo::main(std::env::args().skip(2));
    }
    eprintln!(
        "The window is not connected to the laptop yet. Build it with `--features demo` and start it with `--demo`."
    );
    ExitCode::FAILURE
}
