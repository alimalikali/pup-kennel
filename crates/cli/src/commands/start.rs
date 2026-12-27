//! Starting projects, and waiting until they listen.

use std::{
    io::{self, IsTerminal, Write},
    time::{Duration, Instant},
};

use kennel_core::{
    HolderKind, Project,
    engine::{Kennel, Ready, StartError, StartOptions},
    words::{self, one_line},
};

use crate::{
    exit::{Exit, Failure},
    output::page::Page,
    wiring::Parts,
};

/// How long a project may take until it listens on its port.
const TIME_TO_LISTEN: Duration = Duration::from_secs(60);

/// `kennel start <project>`
pub fn start(
    parts: &Parts,
    typed: &str,
    options: StartOptions,
    wait: bool,
    page: &mut Page,
) -> Result<(), Failure> {
    let kennel = parts.kennel()?;
    let project = kennel.find(typed)?;
    let begin = Instant::now();
    let _line = Waiting::for_start_of(&project);
    kennel.start(&project.id, options).map_err(|problem| not_started(problem, &project))?;
    if wait {
        page.line(until_ready(&kennel, &project, begin)?);
    } else {
        page.line(format!("Started {}", one_line(&project.name)));
    }
    Ok(())
}

/// `kennel restart <project>`
pub fn restart(parts: &Parts, typed: &str, page: &mut Page) -> Result<(), Failure> {
    let kennel = parts.kennel()?;
    let project = kennel.find(typed)?;
    let begin = Instant::now();
    let _line = Waiting::for_start_of(&project);
    kennel.restart(&project.id).map_err(|problem| not_started(problem, &project))?;
    page.line(until_ready(&kennel, &project, begin)?);
    Ok(())
}

/// Wait until a started project listens, and say where.
pub fn until_ready(kennel: &Kennel, project: &Project, begin: Instant) -> Result<String, Failure> {
    let name = one_line(&project.name);
    let ready = kennel.wait_until_ready(&project.id, TIME_TO_LISTEN);
    let ready = ready.map_err(|problem| not_started(problem, project))?;
    let time = format!("{:.1} s", begin.elapsed().as_secs_f32());
    match (ready, project.port) {
        (Ready::On(port), Some(saved)) if port != saved => {
            Ok(format!("{name} listens on port {port}, not on {saved}: http://localhost:{port} ({time})"))
        }
        (Ready::On(port), _) => {
            Ok(format!("{name} listens on port {port}: http://localhost:{port} ({time})"))
        }
        (Ready::WithoutPort, _) => Ok(format!("{name} runs")),
        (Ready::StillStarting, _) => {
            let port = project.port.map_or_else(|| "a port".to_owned(), |port| format!("port {port}"));
            let waited = words::duration(TIME_TO_LISTEN);
            let problem = format!("{name} runs, but does not listen on {port} after {waited}");
            Err(Failure::new(Exit::Failed, problem)
                .with_next(format!("See what it prints: kennel logs {}", project.id)))
        }
    }
}

/// Why it did not start, and what to do about it.
pub fn not_started(problem: StartError, project: &Project) -> Failure {
    let next = match &problem {
        StartError::PortTaken { holder, .. } => match &holder.kind {
            HolderKind::System { stop_command: Some(command) } => {
                Some(format!("It belongs to the system. To close the port, run: {command}"))
            }
            HolderKind::System { stop_command: None } => Some("It belongs to the system".to_owned()),
            _ => Some(format!(
                "To stop it and start {}, run: kennel start {} --take-port",
                one_line(&project.name),
                project.id
            )),
        },
        StartError::Ended { last_lines, .. } if last_lines.is_empty() => {
            Some("It printed nothing".to_owned())
        }
        StartError::Ended { last_lines, .. } => Some(format!("It printed:\n{}", last_lines.join("\n"))),
        _ => None,
    };
    let failure = Failure::from(problem);
    match next {
        Some(next) => failure.with_next(next),
        None => failure,
    }
}

/// One line that says what a person waits for. It is gone when the wait is over.
struct Waiting {
    is_shown: bool,
}

impl Waiting {
    fn for_start_of(project: &Project) -> Self {
        let is_shown = io::stderr().is_terminal();
        if is_shown {
            let what = match project.port {
                Some(port) => format!("to listen on port {port}"),
                None => "to start".to_owned(),
            };
            let _ = write!(io::stderr(), "Waiting for {} {what}…", one_line(&project.name));
        }
        Self { is_shown }
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        if self.is_shown {
            // Back to the first column, and erase the line.
            let _ = write!(io::stderr(), "\r\x1b[K");
        }
    }
}
