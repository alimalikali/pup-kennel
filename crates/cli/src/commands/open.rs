//! Opening a project in the browser, and the window.

use std::{
    env,
    ffi::{OsStr, OsString},
    time::{Duration, Instant},
};

use kennel_core::{ProjectState, engine::StartOptions, words::one_line};

use super::{
    find,
    show::{Need, look},
    start::{Waiting, not_started, until_ready},
};
use crate::{
    exit::{Exit, Failure},
    launch::{Launched, launch},
    output::page::Page,
    wiring::Parts,
};

/// `kennel open <project>`
pub fn project(parts: &Parts, typed: &str, page: &mut Page) -> Result<(), Failure> {
    let kennel = parts.kennel()?;
    let project = find(&kennel, typed)?;
    let begin = Instant::now();
    let mut projects = look(parts, Need::WhatRuns)?.projects.into_iter();
    let now = projects.find(|view| view.project.id == project.id);
    let (state, open) = now.map_or((ProjectState::Off, Vec::new()), |view| (view.state, view.ports));
    let port = match state {
        ProjectState::Awake | ProjectState::Elsewhere(_) => open.first().copied(),
        ProjectState::Asleep => {
            kennel.wake(&project.id)?;
            open.first().copied()
        }
        ProjectState::Starting => {
            let _line = Waiting::for_start_of(&project);
            until_ready(&kennel, &project, begin, page)?
        }
        ProjectState::Off | ProjectState::Failed(_) | ProjectState::FolderMissing => {
            let _line = Waiting::for_start_of(&project);
            let started = kennel.start(&project.id, StartOptions::default());
            started.map_err(|problem| not_started(problem, &project))?;
            until_ready(&kennel, &project, begin, page)?
        }
    };
    let name = one_line(&project.name);
    let Some(port) = port else {
        let problem = format!("{name} runs, but there is no page to open, because it listens on no port");
        return Err(Failure::new(Exit::Failed, problem));
    };
    let address = format!("http://localhost:{port}");
    let failed = |next: &str| Failure::new(Exit::Failed, format!("Could not open {address}")).with_next(next);
    match launch("xdg-open".as_ref(), Some(&address), Duration::from_secs(2)) {
        Ok(Launched::Well) => {
            page.line(format!("Opened {address}"));
            Ok(())
        }
        Ok(Launched::Badly) => Err(failed("Check in the system settings which browser opens pages")),
        Ok(Launched::Missing) => Err(failed("Install the package xdg-utils and try again")),
        Err(error) => Err(failed(&error.to_string())),
    }
}

/// `kennel window`
pub fn window(parts: &Parts) -> Result<(), Failure> {
    // The one that belongs to this program, also when another version is in `PATH`.
    let beside = parts.program.with_file_name("pup-kennel");
    let window: OsString = if beside.is_file() { beside.into() } else { "pup-kennel".into() };
    match launch(&window, None, Duration::from_millis(500)) {
        Ok(Launched::Well) => Ok(()),
        Ok(Launched::Badly) => {
            Err(Failure::new(Exit::Failed, "The window did not open").with_next(why(&window)))
        }
        Ok(Launched::Missing) => {
            Err(Failure::new(Exit::Failed, "The window is not installed: there is no program pup-kennel"))
        }
        Err(error) => Err(Failure::new(Exit::Failed, format!("The window could not be started: {error}"))),
    }
}

fn why(window: &OsStr) -> String {
    if env::var_os("DISPLAY").is_none() && env::var_os("WAYLAND_DISPLAY").is_none() {
        return "It needs a desktop, and this terminal has none".to_owned();
    }
    format!("To see why, run: {}", window.to_string_lossy())
}
