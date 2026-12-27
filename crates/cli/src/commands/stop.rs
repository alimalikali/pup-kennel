//! Stopping projects and closing ports.

use kennel_core::{
    Port,
    engine::{CloseError, Kennel},
    traits::Stop,
    words::one_line,
};

use super::{
    find,
    show::{Need, look},
    start::Waiting,
};
use crate::{
    exit::{Exit, Failure},
    output::{page::Page, text},
    wiring::Parts,
};

/// `kennel stop <project or port>…`. Goes on when one of them can't be stopped.
pub fn stop(parts: &Parts, targets: &[String], now: bool, yes: bool, page: &mut Page) -> Result<(), Failure> {
    let kennel = parts.kennel()?;
    let how = if now { Stop::Now } else { Stop::Gently };
    let mut problems = Vec::new();
    let mut freed = Vec::new();
    for target in targets {
        // A number is always a port, also when it can't be one, such as 70000.
        let digits = target.trim().trim_start_matches(':');
        let is_port = !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit());
        let stopped =
            if is_port { close(&kennel, target, how, yes, &mut freed) } else { end(&kennel, target, how) };
        match stopped {
            Ok(said) => page.line(said),
            Err(problem) => problems.push(problem),
        }
    }
    Failure::all(problems)
}

/// `kennel leftovers --stop`. Goes on when one of them can't be stopped.
pub fn leftovers(parts: &Parts, page: &mut Page) -> Result<(), Failure> {
    let strays = look(parts, Need::WhatRuns)?.strays;
    let kennel = parts.kennel()?;
    let mut problems = Vec::new();
    for stray in strays.iter().filter(|stray| stray.left_running) {
        let name = one_line(&stray.name);
        let _line = Waiting::until(&format!("{name} to end"));
        match kennel.stop_stray(stray) {
            Ok(()) => page.line(format!("Stopped {name}. {}", text::free(&stray.ports))),
            Err(problem) => problems.push(Failure::from(problem).about(&name)),
        }
    }
    if page.text().is_empty() && problems.is_empty() {
        page.line("Nothing was left running.");
    }
    Failure::all(problems)
}

fn end(kennel: &Kennel, typed: &str, how: Stop) -> Result<String, Failure> {
    let project = find(kennel, typed)?;
    let name = one_line(&project.name);
    let _line = Waiting::until(&format!("{name} to end"));
    kennel.stop(&project.id, how)?;
    Ok(format!("Stopped {name}"))
}

/// `freed` are the ports that this command closed already. One server often holds several of them.
fn close(
    kennel: &Kennel,
    typed: &str,
    how: Stop,
    yes: bool,
    freed: &mut Vec<Port>,
) -> Result<String, Failure> {
    let port: Port = typed.parse().map_err(|problem| Failure::new(Exit::Usage, problem))?;
    let _line = Waiting::until(&format!("port {port} to be free"));
    match kennel.close_port_as(port, yes, how) {
        Err(CloseError::Free(_)) if freed.contains(&port) => Ok(text::free(&[port])),
        Err(problem) => Err(not_closed(problem, yes)),
        Ok(closed) => {
            let ports: Vec<Port> = [port].into_iter().chain(closed.also_closed).collect();
            freed.extend(&ports);
            Ok(format!("Stopped {}. {}", one_line(&closed.holder.name), text::free(&ports)))
        }
    }
}

/// Why a port is still in use, and what to do about it.
pub fn not_closed(problem: CloseError, yes: bool) -> Failure {
    match problem {
        // Whoever said yes already gets this only for what the command itself runs in.
        CloseError::NotADevServer { port, holder } if yes => Failure::new(
            Exit::Failed,
            format!("Port {port} is used by {}, which this command runs in", one_line(&holder.name)),
        ),
        CloseError::NotADevServer { port, .. } => {
            Failure::from(problem).with_next(format!("To stop it anyway, run: kennel stop {port} --yes"))
        }
        problem => problem.into(),
    }
}
