//! Starting projects, and waiting until they listen.

use std::{
    io::{self, IsTerminal, Read, Write},
    os::unix::net::UnixStream,
    thread,
    time::{Duration, Instant},
};

use kennel_core::{
    HolderKind, Port, Project, ProjectState,
    engine::{Kennel, Ready, StartError, StartOptions},
    words::{self, one_line},
};
use signal_hook::{consts::SIGINT, low_level};

use super::{find, show::look_at, stop::not_closed};
use crate::{
    exit::{Exit, Failure},
    output::{
        page::{Page, columns},
        table::cut,
    },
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
    let project = find(&kennel, typed)?;
    let begin = Instant::now();
    let before = look_at(parts, &project.id)?;
    if before.as_ref().is_some_and(|view| view.state == ProjectState::Asleep) {
        let asleep = format!("\"{}\" is asleep", one_line(&project.name));
        let next = format!("To wake it, run: kennel wake {}", project.id);
        return Err(Failure::new(Exit::Failed, asleep).with_next(next));
    }
    let _line = Waiting::for_start_of(&project);
    kennel.start(&project.id, options).map_err(|problem| not_started(problem, &project))?;
    if options.take_port
        && let Some(holder) = before.and_then(|view| view.port_taken_by)
    {
        page.line(format!("Stopped {}", one_line(&holder.name)));
    }
    if wait {
        until_ready(&kennel, &project, begin, page)?;
    } else {
        page.line(format!("Started {}", one_line(&project.name)));
    }
    Ok(())
}

/// `kennel restart <project>`
pub fn restart(parts: &Parts, typed: &str, page: &mut Page) -> Result<(), Failure> {
    let kennel = parts.kennel()?;
    let project = find(&kennel, typed)?;
    let begin = Instant::now();
    let _line = Waiting::for_start_of(&project);
    kennel.restart(&project.id).map_err(|problem| not_started(problem, &project))?;
    until_ready(&kennel, &project, begin, page)?;
    Ok(())
}

/// Wait until a started project listens, and say where. Returns its port, if it has one.
pub fn until_ready(
    kennel: &Kennel,
    project: &Project,
    begin: Instant,
    page: &mut Page,
) -> Result<Option<Port>, Failure> {
    let name = one_line(&project.name);
    // Without this, Ctrl+C ends the command just as well, only without a word.
    let _ = explain_ctrl_c(format!("{name} keeps running. To stop it, run: kennel stop {}", project.id));
    let ready = kennel.wait_until_ready(&project.id, TIME_TO_LISTEN);
    match ready.map_err(|problem| not_started(problem, project))? {
        Ready::On(port) => {
            let other = project.port.filter(|saved| *saved != port);
            let other = other.map(|saved| format!(", not on {saved}")).unwrap_or_default();
            let time = begin.elapsed().as_secs_f32();
            page.line(format!("{name} listens on port {port}{other}: http://localhost:{port} ({time:.1} s)"));
            Ok(Some(port))
        }
        Ready::WithoutPort => {
            page.line(format!("{name} runs. It does not listen on a port"));
            Ok(None)
        }
        Ready::StillStarting => {
            let port = project.port.map_or_else(|| "a port".to_owned(), |port| format!("port {port}"));
            let waited = words::duration(TIME_TO_LISTEN);
            let problem = format!("{name} runs, but does not listen on {port} after {waited}");
            let next = format!("To see what it prints, run: kennel logs {}", project.id);
            Err(Failure::new(Exit::Failed, problem).with_next(next))
        }
    }
}

/// Why it did not start, and what to do about it.
pub fn not_started(problem: StartError, project: &Project) -> Failure {
    let problem = match problem {
        // Whoever takes the port has decided already.
        StartError::Close(problem) => return not_closed(problem, true),
        problem => problem,
    };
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
        StartError::AlreadyRunning(_) => Some(format!("To open it, run: kennel open {}", project.id)),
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

/// Ctrl+C ends only the wait, not what somebody waits for. Say so before it ends the command.
fn explain_ctrl_c(what_goes_on: String) -> io::Result<()> {
    let (mut pressed, press) = UnixStream::pair()?;
    low_level::pipe::register(SIGINT, press)?;
    thread::spawn(move || {
        if pressed.read_exact(&mut [0]).is_ok() {
            erase_line();
            let _ = writeln!(io::stderr(), "{what_goes_on}");
            // A script that runs this command ends, too, only when the signal itself ends it.
            let _ = low_level::emulate_default_handler(SIGINT);
        }
    });
    Ok(())
}

/// One line that says what a person waits for. It is gone when the wait is over.
pub struct Waiting;

impl Waiting {
    pub fn for_start_of(project: &Project) -> Self {
        let name = one_line(&project.name);
        match project.port {
            Some(port) => Self::until(&format!("{name} to listen on port {port}")),
            None => Self::until(&format!("{name} to start")),
        }
    }

    /// `what` goes on after `Waiting for`.
    pub fn until(what: &str) -> Self {
        if io::stderr().is_terminal() {
            let line = format!("Waiting for {what}…");
            // In one row, also with the ^C that a terminal adds, because only one is erased.
            let _ = write!(io::stderr(), "{}", cut(&line, columns(io::stderr()).saturating_sub(3)));
        }
        Self
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        erase_line();
    }
}

fn erase_line() {
    if io::stderr().is_terminal() {
        // Back to the first column, and erase the line.
        let _ = write!(io::stderr(), "\r\x1b[K");
    }
}
