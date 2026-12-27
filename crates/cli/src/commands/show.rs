//! The commands that only look.

use std::{thread, time::Duration};

use kennel_core::Overview;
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
    pages::everything(&look(parts, Need::ProcessorUse)?, &parts.paths.home, page);
    Ok(())
}

/// `kennel list`
pub fn list(parts: &Parts, format: Format, page: &mut Page) -> Result<(), Failure> {
    if format.json {
        return print(&json::Projects::from(&look(parts, Need::ProcessorUse)?), page);
    }
    pages::list(&look(parts, Need::WhatRuns)?, &parts.paths.home, page);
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
