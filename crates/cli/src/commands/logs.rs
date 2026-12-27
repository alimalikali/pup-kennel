//! What a project printed.

use std::{
    io::{self, Write},
    thread,
    time::Duration,
};

use kennel_core::{Project, traits::SupervisorError, words::one_line};
use kennel_runner::LogFollower;

use super::find;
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
    if follow {
        return follow_log(parts, &project, lines);
    }
    let lines = kennel.log_tail(&project.id, lines)?;
    if lines.is_empty() {
        // Not in the output itself, because the project did not say this.
        let _ = writeln!(io::stderr(), "{} has not printed anything yet", one_line(&project.name));
    }
    for line in lines {
        page.line(line);
    }
    Ok(())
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
