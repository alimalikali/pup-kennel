//! The commands that only look.

use std::{thread, time::Duration};

use kennel_core::Overview;
use serde::Serialize;

use crate::{
    args::Format,
    exit::{Exit, Failure},
    output::{
        json,
        page::{Page, Tone},
        text,
    },
    wiring::Parts,
};

/// Processor use is what happened between two looks, so they must be some time apart.
const BETWEEN_LOOKS: Duration = Duration::from_millis(150);

/// What a look has to find out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Need {
    /// What runs. One look is enough.
    WhatRuns,
    /// How much everything uses the processor, too.
    ProcessorUse,
}

/// Look at the laptop, once or twice.
pub fn look(parts: &Parts, need: Need) -> Result<Overview, Failure> {
    let mut monitor = parts.monitor()?;
    // The first look leaves out why projects ended, unless somebody asks for it.
    monitor.expect_failure();
    let overview = monitor.look()?;
    if need == Need::WhatRuns {
        return Ok(overview);
    }
    thread::sleep(BETWEEN_LOOKS);
    Ok(monitor.look()?)
}

/// `kennel` alone.
pub fn everything(parts: &Parts, page: &mut Page) -> Result<(), Failure> {
    let overview = look(parts, Need::ProcessorUse)?;
    page.line_in(&overview.headline.text, Tone::Strong);
    page.gap();
    if overview.projects.is_empty() {
        page.line(NO_PROJECTS);
    } else {
        text::projects(&overview, &parts.paths.home, true).write(page);
    }
    let mut strays = overview.strays.iter().filter(|stray| stray.saved_as.is_none()).peekable();
    if strays.peek().is_some() {
        page.gap();
        page.line_in("Outside Kennel", Tone::Quiet);
        text::strays(strays, overview.taken_at, true).write(page);
    }
    Ok(())
}

const NO_PROJECTS: &str = "No projects yet. Go to the folder of one and type: kennel add";

/// `kennel list`
pub fn list(parts: &Parts, format: Format, page: &mut Page) -> Result<(), Failure> {
    if format.json {
        return print(&json::Projects::from(&look(parts, Need::ProcessorUse)?), page);
    }
    let overview = look(parts, Need::WhatRuns)?;
    if overview.projects.is_empty() {
        page.line(NO_PROJECTS);
    }
    text::projects(&overview, &parts.paths.home, false).write(page);
    Ok(())
}

/// `kennel ports`
pub fn ports(parts: &Parts, format: Format, page: &mut Page) -> Result<(), Failure> {
    let overview = look(parts, Need::WhatRuns)?;
    if format.json {
        return print(&json::Ports::from(&overview), page);
    }
    if overview.ports.is_empty() {
        page.line("No port is in use.");
    }
    text::ports(&overview).write(page);
    Ok(())
}

/// `kennel status`
pub fn status(parts: &Parts, format: Format, page: &mut Page) -> Result<(), Failure> {
    let overview = look(parts, Need::ProcessorUse)?;
    if format.json {
        return print(&json::Status::from(&overview), page);
    }
    page.line_in(&overview.headline.text, Tone::Strong);
    page.gap();
    text::readings(&overview.machine).write(page);
    page.gap();
    page.line_in("Who uses the memory", Tone::Quiet);
    text::groups(&overview).write(page);
    Ok(())
}

/// Print JSON.
pub fn print(answer: &impl Serialize, page: &mut Page) -> Result<(), Failure> {
    let answer = serde_json::to_string_pretty(answer);
    page.line(answer.map_err(|error| Failure::new(Exit::Failed, error))?);
    Ok(())
}
