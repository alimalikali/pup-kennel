//! Putting projects to sleep, and waking them.

use std::{
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant},
};

use kennel_core::words::one_line;

use crate::{
    exit::{Exit, Failure},
    output::page::Page,
    wiring::Parts,
};

/// systemd waits 5 seconds for `kennel wake --all` when the service that wakes projects has ended.
const TIME_TO_WAKE: Duration = Duration::from_secs(4);

/// `kennel sleep <project>`
pub fn sleep(parts: &Parts, typed: &str, page: &mut Page) -> Result<(), Failure> {
    let kennel = parts.kennel()?;
    let project = kennel.find(typed)?;
    kennel.sleep(&project.id)?;
    let name = one_line(&project.name);
    page.line(match project.port {
        Some(port) => format!("{name} is asleep. It wakes when somebody opens http://localhost:{port}"),
        None => format!("{name} is asleep. To wake it, type: kennel wake {}", project.id),
    });
    Ok(())
}

/// `kennel wake <project>`
pub fn wake(parts: &Parts, typed: &str, page: &mut Page) -> Result<(), Failure> {
    let kennel = parts.kennel()?;
    let project = kennel.find(typed)?;
    kennel.wake(&project.id)?;
    page.line(format!("{} is awake", one_line(&project.name)));
    Ok(())
}

/// `kennel wake --all`. It asks nobody but systemd, so that it also works when little else does, and one
/// project that doesn't answer keeps no other one asleep.
pub fn wake_all(parts: &Parts, page: &mut Page) -> Result<(), Failure> {
    let deadline = Instant::now() + TIME_TO_WAKE;
    let units = parts.supervisor.units()?;
    let sleeping: Vec<_> = units.into_iter().filter(|unit| unit.frozen).map(|unit| unit.project).collect();
    if sleeping.is_empty() {
        page.line("Nothing sleeps.");
        return Ok(());
    }
    let (sender, answers) = mpsc::channel();
    for project in sleeping.iter().cloned() {
        let (sender, supervisor) = (sender.clone(), Arc::clone(&parts.supervisor));
        thread::spawn(move || {
            let woken = supervisor.wake(&project);
            let _ = sender.send((project, woken));
        });
    }
    let mut waiting = sleeping;
    let mut problems = Vec::new();
    while !waiting.is_empty() {
        let left = deadline.saturating_duration_since(Instant::now());
        let Ok((project, woken)) = answers.recv_timeout(left) else { break };
        waiting.retain(|other| *other != project);
        match woken {
            Ok(()) => page.line(format!("{project} is awake")),
            Err(problem) => problems.push(Failure::from(problem)),
        }
    }
    problems.extend(waiting.iter().map(|project| {
        Failure::new(
            Exit::Failed,
            format!("\"{project}\" did not wake within {} seconds", TIME_TO_WAKE.as_secs()),
        )
    }));
    Failure::all(problems)
}
