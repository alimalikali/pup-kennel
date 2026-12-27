//! The commands that only look.

use std::{thread, time::Duration};

use kennel_core::{Overview, ProjectId, ProjectView};
use serde::Serialize;

use crate::{
    args::Format,
    exit::{Exit, Failure},
    output::{json, page::Page, pages},
    wiring::Parts,
};

/// Processor use is what happened between two looks, so they must be some time apart.
const BETWEEN_LOOKS: Duration = Duration::from_millis(150);

/// What a look has to find out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Need {
    /// What runs now.
    WhatRuns,
    /// How projects ended, too. Only systemd knows that.
    HowTheyEnded,
    /// How much everything uses the processor, too. This takes a second look.
    ProcessorUse,
}

/// Look at the laptop.
pub fn look(parts: &Parts, need: Need) -> Result<Overview, Failure> {
    let mut monitor = parts.monitor()?;
    if need == Need::HowTheyEnded {
        monitor.expect_failure();
    }
    let overview = monitor.look()?;
    if need != Need::ProcessorUse {
        return Ok(overview);
    }
    // A second look also learns how projects ended.
    thread::sleep(BETWEEN_LOOKS);
    Ok(monitor.look()?)
}

/// Look at one project. `None` when it is not saved any more.
pub fn look_at(parts: &Parts, project: &ProjectId) -> Result<Option<ProjectView>, Failure> {
    let mut projects = look(parts, Need::WhatRuns)?.projects.into_iter();
    Ok(projects.find(|view| view.project.id == *project))
}

/// `kennel` alone.
pub fn everything(parts: &Parts, page: &mut Page) -> Result<(), Failure> {
    pages::everything(&look(parts, Need::ProcessorUse)?, &parts.paths.home, page);
    Ok(())
}

/// `kennel list`
pub fn list(parts: &Parts, format: Format, page: &mut Page) -> Result<(), Failure> {
    if format.json {
        return print(&json::Projects::from(&look(parts, Need::ProcessorUse)?), page);
    }
    pages::list(&look(parts, Need::HowTheyEnded)?, &parts.paths.home, page);
    Ok(())
}

/// `kennel ports`
pub fn ports(parts: &Parts, format: Format, page: &mut Page) -> Result<(), Failure> {
    let overview = look(parts, Need::WhatRuns)?;
    if format.json {
        return print(&json::Ports::from(&overview), page);
    }
    pages::ports(&overview, page);
    Ok(())
}

/// `kennel status`
pub fn status(parts: &Parts, format: Format, page: &mut Page) -> Result<(), Failure> {
    let overview = look(parts, Need::ProcessorUse)?;
    if format.json {
        return print(&json::Status::from(&overview), page);
    }
    pages::status(&overview, page);
    Ok(())
}

/// `kennel leftovers`
pub fn leftovers(parts: &Parts, format: Format, page: &mut Page) -> Result<(), Failure> {
    if format.json {
        return print(&json::Leftovers::from(&look(parts, Need::ProcessorUse)?), page);
    }
    pages::leftovers(&look(parts, Need::WhatRuns)?, page);
    Ok(())
}

/// Print JSON.
fn print(answer: &impl Serialize, page: &mut Page) -> Result<(), Failure> {
    let answer = serde_json::to_string_pretty(answer);
    page.line(answer.map_err(|error| Failure::new(Exit::Failed, error))?);
    Ok(())
}
