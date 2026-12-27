//! One function per command.

mod leftovers;
mod show;

use std::path::PathBuf;

use crate::{
    args::{Args, Command},
    exit::Failure,
    output::page::Page,
    wiring::Parts,
};

/// Do what was typed. What it says goes to `page`, also when it fails later on.
pub fn run(args: Args, program: PathBuf, page: &mut Page) -> Result<(), Failure> {
    let parts = Parts::new(program)?;
    match args.command {
        None => show::everything(&parts, page),
        Some(Command::List(format)) => show::list(&parts, format, page),
        Some(Command::Ports(format)) => show::ports(&parts, format, page),
        Some(Command::Status(format)) => show::status(&parts, format, page),
        Some(Command::Leftovers { stop: true, .. }) => leftovers::stop(&parts, page),
        Some(Command::Leftovers { format, .. }) => leftovers::list(&parts, format, page),
    }
}
