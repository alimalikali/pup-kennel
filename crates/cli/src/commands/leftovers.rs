//! Dev servers that were left running.

use kennel_core::{
    Stray,
    words::{bytes, one_line},
};

use super::show::{Need, look, print};
use crate::{
    args::Format,
    exit::Failure,
    output::{
        json,
        page::Page,
        text,
    },
    wiring::Parts,
};

/// `kennel leftovers`
pub fn list(parts: &Parts, format: Format, page: &mut Page) -> Result<(), Failure> {
    if format.json {
        return print(&json::Leftovers::from(&look(parts, Need::ProcessorUse)?), page);
    }
    let overview = look(parts, Need::WhatRuns)?;
    let leftovers: Vec<&Stray> = overview.strays.iter().filter(|stray| stray.left_running).collect();
    if leftovers.is_empty() {
        page.line("Nothing was left running.");
        return Ok(());
    }
    text::strays(leftovers.iter().copied(), overview.taken_at, false).write(page);
    page.gap();
    let memory = bytes(leftovers.iter().map(|stray| stray.memory).sum());
    let (them, all) = if leftovers.len() == 1 { ("It holds", "") } else { ("They hold", " all") };
    page.line(format!("{them} {memory}. To stop{all}, type: kennel leftovers --stop"));
    Ok(())
}

/// `kennel leftovers --stop`. Goes on when one can't be stopped.
pub fn stop(parts: &Parts, page: &mut Page) -> Result<(), Failure> {
    let overview = look(parts, Need::WhatRuns)?;
    let leftovers: Vec<&Stray> = overview.strays.iter().filter(|stray| stray.left_running).collect();
    if leftovers.is_empty() {
        page.line("Nothing was left running.");
        return Ok(());
    }
    let kennel = parts.kennel()?;
    let mut problems = Vec::new();
    for stray in leftovers {
        let name = one_line(&stray.name);
        match kennel.stop_stray(stray) {
            Ok(()) => page.line(format!("Stopped {name}. {}", text::free(&stray.ports))),
            Err(problem) => problems.push(Failure::from(problem).about(&name)),
        }
    }
    Failure::all(problems)
}
