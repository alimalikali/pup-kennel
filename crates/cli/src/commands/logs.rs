//! What a project printed.

use std::{
    io::{self, Write},
    thread,
    time::Duration,
};

use kennel_core::{Project, ProjectState, traits::SupervisorError, words::one_line};
use kennel_runner::LogFollower;

use super::{find, show::look_at};
use crate::{
    exit::Failure,
    output::page::{Page, write},
    wiring::Parts,
};

/// Time between two looks at what was added.
const BETWEEN_LOOKS: Duration = Duration::from_millis(200);

/// `kennel logs <project>`
pub fn logs(parts: &Parts, typed: &str, lines: usize, follow: bool, page: &mut Page) -> Result<(), Failure> {
    let kennel = parts.kennel()?;
    let project = find(&kennel, typed)?;
    let name = one_line(&project.name);
    let view = look_at(parts, &project.id).unwrap_or_default();
    let is_elsewhere = view.is_some_and(|view| matches!(view.state, ProjectState::Elsewhere(_)));
    if is_elsewhere {
        note(&format!("Kennel did not start {name}, so what it prints now is where it was started"));
    }
    if follow {
        return follow_log(parts, &project, lines);
    }
    let printed = kennel.log_tail(&project.id, lines)?;
    if printed.is_empty() && lines > 0 && !is_elsewhere {
        note(&format!("{name} has not printed anything yet"));
    }
    for line in printed {
        page.line(line);
    }
    Ok(())
}

/// Say something about the output. It is not in the output itself, because the project did not say it.
fn note(text: &str) {
    let _ = writeln!(io::stderr(), "{text}");
}

/// Print what comes until somebody stops it with Ctrl+C, or nobody reads it any more.
fn follow_log(parts: &Parts, project: &Project, lines: usize) -> Result<(), Failure> {
    let unreadable = |source| SupervisorError::File { path: parts.supervisor.log_path(&project.id), source };
    let (mut follower, mut lines) = LogFollower::new(&parts.paths, &project.id, lines).map_err(unreadable)?;
    loop {
        if !lines.is_empty() && !write(&(lines.join("\n") + "\n"))? {
            return Ok(());
        }
        thread::sleep(BETWEEN_LOOKS);
        lines = follower.new_lines().map_err(unreadable)?;
    }
}
