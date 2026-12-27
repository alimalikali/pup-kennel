//! The window with a pretend laptop, to look at it and to try it out.
//!
//! `pup-kennel --demo` opens it. `pup-kennel --demo --screenshot file.png` draws it into a file and needs no
//! screen for that.

mod laptop;
mod picture;
mod worker;

use std::process::ExitCode;

use kennel_core::testing::HOME;

use crate::window::{Options, run};

/// Run the demo with these arguments.
pub fn main(arguments: impl Iterator<Item = String>) -> ExitCode {
    let wanted = match picture::Wanted::read(arguments) {
        Ok(wanted) => wanted,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::from(2);
        }
    };
    let ended = match &wanted.file {
        Some(file) => picture::take(&wanted, file),
        None => run(|emit| worker::start(emit, wanted.data), Options { home: HOME.into() })
            .map_err(|error| error.to_string()),
    };
    match ended {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
