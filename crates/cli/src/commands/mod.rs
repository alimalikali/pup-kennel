//! One function per command.

mod completions;
mod logs;
mod open;
mod saved;
mod show;
pub mod sleep;
mod start;
mod stop;

use std::path::PathBuf;

use kennel_core::{
    Project,
    engine::{FindError, Kennel, StartOptions},
};

use crate::{
    args::{Args, Command},
    doctor::doctor,
    exit::Failure,
    output::page::Page,
    watch::watch,
    wiring::Parts,
};

/// Find the project that somebody means, and say how to see them all when there is no such project.
fn find(kennel: &Kennel, typed: &str) -> Result<Project, Failure> {
    kennel.find(typed).map_err(|problem| match problem {
        FindError::Unknown { suggestion: None, .. } => {
            Failure::from(problem).with_next("To see your projects, run: kennel list")
        }
        _ => problem.into(),
    })
}

/// Do what was typed. What it says goes to `page`, also when it fails later on.
pub fn run(args: Args, program: PathBuf, page: &mut Page) -> Result<(), Failure> {
    if let Some(Command::Completions { shell }) = args.command {
        // Made while a package is built, where nobody has a session.
        completions::print(shell, page);
        return Ok(());
    }
    let parts = Parts::new(program)?;
    match args.command {
        None => show::everything(&parts, page),
        Some(Command::List(format)) => show::list(&parts, format, page),
        Some(Command::Ports(format)) => show::ports(&parts, format, page),
        Some(Command::Status(format)) => show::status(&parts, format, page),
        Some(Command::Leftovers { stop: true, .. }) => stop::leftovers(&parts, page),
        Some(Command::Leftovers { format, .. }) => show::leftovers(&parts, format, page),
        Some(Command::Start { project, no_wait, take_port }) => {
            start::start(&parts, &project, StartOptions { take_port }, !no_wait, page)
        }
        Some(Command::Restart { project }) => start::restart(&parts, &project, page),
        Some(Command::Stop { targets, now, yes }) => stop::stop(&parts, &targets, now, yes, page),
        Some(Command::Quit { app, now }) => stop::quit(&parts, &app, now, page),
        Some(Command::Wake { project: Some(project), .. }) => sleep::wake(&parts, &project, page),
        Some(Command::Wake { .. }) => sleep::wake_all(&parts.supervisor, page),
        Some(Command::Sleep { project }) => sleep::sleep(&parts, &project, page),
        Some(Command::Watch) => watch(&parts, page),
        Some(Command::Open { project }) => open::project(&parts, &project, page),
        Some(Command::Window) => open::window(&parts),
        Some(Command::Logs { project, lines, follow }) => logs::logs(&parts, &project, lines, follow, page),
        Some(Command::Add { folder, changes }) => saved::add(&parts, folder, changes, page),
        Some(Command::Edit { project, folder, changes }) => {
            saved::edit(&parts, &project, folder, changes, page)
        }
        Some(Command::Remove { project }) => saved::remove(&parts, &project, page),
        Some(Command::Import) => saved::import(&parts, page),
        Some(Command::Doctor) => doctor(&parts, page),
        Some(Command::Completions { .. }) => Ok(()),
    }
}
