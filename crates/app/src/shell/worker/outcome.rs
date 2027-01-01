//! Does what somebody asked for, and says how it went.

use std::{
    fmt::Display,
    io::{self, ErrorKind},
    net::{IpAddr, Ipv4Addr, Ipv6Addr, TcpListener},
    thread::{self, ScopedJoinHandle},
    time::Duration,
};

use kennel_core::{
    HolderKind, Port, ProjectId, Stray,
    engine::{CloseError, Kennel, QuitError, Ready, StartError, StartOptions, StopError},
    traits::Stop,
};

use crate::messages::{Offer, Outcome, Task};

/// How long a project may take until it listens on its port.
const TIME_TO_LISTEN: Duration = Duration::from_secs(60);

/// Do a task. `strays` are the dev servers that the window shows. Without an outcome, a project started and
/// [`of_start`] waits for the rest.
pub fn of(kennel: &Kennel, strays: &[Stray], task: &Task) -> Option<Outcome> {
    let started = |id, result: Result<(), StartError>| result.err().map(|problem| not_started(id, problem));
    Some(match task {
        Task::Start { id, take_port } => {
            return started(id, kennel.start(id, StartOptions { take_port: *take_port }));
        }
        Task::Restart(id) => return started(id, kennel.restart(id)),
        Task::Stop { id, how } => match kennel.stop(id, *how) {
            // It ended by itself, or by force while this waited. That is what they wanted.
            Err(StopError::NotRunning(_)) => Outcome::Done(None),
            stopped => quietly(stopped),
        },
        Task::Sleep(id) => quietly(kennel.sleep(id)),
        Task::Wake(id) => quietly(kennel.wake(id)),
        Task::ClosePort { port, sure } => match kennel.close_port(*port, *sure) {
            Ok(closed) => Outcome::Done(Some(free(closed.port, &closed.also_closed))),
            Err(problem) => not_closed(&problem, *sure),
        },
        Task::StopStrays(keys) => stop_all(kennel, strays.iter().filter(|stray| keys.contains(&stray.key))),
        Task::QuitApp { name, how } => match kennel.quit_app(name, *how) {
            // It was closed meanwhile. That is what they wanted.
            Ok(()) | Err(QuitError::NotOpen(_)) => Outcome::Done(Some(format!("{name} has quit"))),
            Err(problem @ QuitError::StillOpen(_)) => {
                let force = Task::QuitApp { name: name.clone(), how: Stop::Now };
                failed(&problem, Some(Offer::Instead("Force quit".to_owned(), force)))
            }
            Err(problem) => failed(&problem, None),
        },
        // The desktop does this one, not Kennel.
        Task::SwitchStartup { .. } => Outcome::Done(None),
        Task::Add(draft) => quietly(kennel.add(draft.clone())),
        Task::Update(id, draft) => quietly(kennel.update(id, draft.clone())),
        Task::Remove(id) => quietly(kennel.remove(id)),
    })
}

/// The window shows enough when it worked.
pub fn quietly<T>(result: Result<T, impl Display>) -> Outcome {
    result.map_or_else(|problem| failed(&problem, None), |_| Outcome::Done(None))
}

fn failed(problem: &impl Display, offer: Option<Offer>) -> Outcome {
    Outcome::Failed { message: problem.to_string(), last_lines: Vec::new(), offer }
}

/// Wait until a project that started is there.
pub fn of_start(kennel: &Kennel, id: &ProjectId) -> Outcome {
    let ready = match kennel.wait_until_ready(id, TIME_TO_LISTEN) {
        Ok(ready) => ready,
        Err(problem) => return not_started(id, problem),
    };
    let project = match kennel.find(id.as_str()) {
        Ok(project) => project,
        Err(problem) => return failed(&problem, None),
    };
    let name = project.name;
    Outcome::Done(match (ready, project.port) {
        (Ready::On(port), Some(saved)) if port != saved => Some(if is_taken(saved) {
            format!("{name} listens on port {port}, because {saved} was taken")
        } else {
            format!("{name} listens on port {port}, not on {saved}")
        }),
        (Ready::On(port), _) => Some(format!("{name} listens on port {port}")),
        (Ready::StillStarting, Some(port)) => {
            Some(format!("{name} runs, but does not listen on port {port} yet"))
        }
        (Ready::StillStarting | Ready::WithoutPort, _) => None,
    })
}

/// Whether somebody listens on a port. Linux lets nobody else have it then.
fn is_taken(port: Port) -> bool {
    let localhost = [IpAddr::from(Ipv4Addr::LOCALHOST), Ipv6Addr::LOCALHOST.into()];
    localhost.iter().any(|&address| {
        TcpListener::bind((address, port.get())).is_err_and(|error| error.kind() == ErrorKind::AddrInUse)
    })
}

fn not_started(id: &ProjectId, problem: StartError) -> Outcome {
    let message = problem.to_string();
    match problem {
        StartError::Ended { last_lines, .. } => Outcome::Failed { message, last_lines, offer: None },
        StartError::PortTaken { holder, .. } => {
            let offer = match holder.kind {
                HolderKind::System { stop_command } => stop_command.map(Offer::Copy),
                HolderKind::Project(_) | HolderKind::Stray(_) | HolderKind::App(_) => Some(Offer::Instead(
                    format!("Stop {} and start", holder.name),
                    Task::Start { id: id.clone(), take_port: true },
                )),
            };
            failed(&message, offer)
        }
        // Whoever takes the port was sure.
        StartError::Close(problem) => not_closed(&problem, true),
        _ => failed(&message, None),
    }
}

fn not_closed(problem: &CloseError, sure: bool) -> Outcome {
    let offer = match problem {
        // Saying yes twice does not help: then it is what Kennel itself runs in.
        CloseError::NotADevServer { port, holder } if !sure => {
            Some(Offer::Instead(format!("Stop {}", holder.name), Task::ClosePort { port: *port, sure: true }))
        }
        CloseError::NeedsRoot { stop_command, .. } => stop_command.clone().map(Offer::Copy),
        _ => None,
    };
    failed(problem, offer)
}

/// Such as `Port 3000 is free` or `Ports 3000, 3001 and 3002 are free`.
fn free(port: Port, others: &[Port]) -> String {
    let Some((last, others)) = others.split_last() else { return format!("Port {port} is free") };
    let first: Vec<String> = [&port].into_iter().chain(others).map(ToString::to_string).collect();
    format!("Ports {} and {last} are free", first.join(", "))
}

/// Stop dev servers outside Kennel, all at the same time, because each may take a while.
fn stop_all<'a>(kennel: &Kennel, strays: impl Iterator<Item = &'a Stray>) -> Outcome {
    let problems: Vec<String> = thread::scope(|scope| {
        let stop = |stray| {
            let stop = move || kennel.stop_stray(stray).map_err(|problem| problem.to_string());
            thread::Builder::new().spawn_scoped(scope, stop)
        };
        let stops: Vec<_> = strays.map(stop).collect();
        let problem = |stop: io::Result<ScopedJoinHandle<'_, Result<(), String>>>| match stop {
            Ok(stop) => stop.join().ok()?.err(),
            Err(error) => Some(error.to_string()),
        };
        stops.into_iter().filter_map(problem).collect()
    });
    if problems.is_empty() { Outcome::Done(None) } else { failed(&problems.join(". "), None) }
}
