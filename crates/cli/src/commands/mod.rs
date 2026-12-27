//! One function per command.

mod leftovers;
mod show;
pub mod sleep;
mod start;
mod stop;

use std::path::PathBuf;

use kennel_core::engine::StartOptions;

use crate::{
    args::{Args, Command},
    exit::Failure,
    output::page::Page,
    watch::watch,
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
        Some(Command::Start { project, no_wait, take_port }) => {
            start::start(&parts, &project, StartOptions { take_port }, !no_wait, page)
        }
        Some(Command::Restart { project }) => start::restart(&parts, &project, page),
        Some(Command::Stop { targets, now, yes }) => stop::stop(&parts, &targets, now, yes, page),
        Some(Command::Wake { project: Some(project), .. }) => sleep::wake(&parts, &project, page),
        Some(Command::Wake { .. }) => sleep::wake_all(&parts, page),
        Some(Command::Sleep { project }) => sleep::sleep(&parts, &project, page),
        Some(Command::Watch) => watch(&parts, page),
    }
}
