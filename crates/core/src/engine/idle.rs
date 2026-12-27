use std::{collections::HashMap, time::Duration};

use super::processor::ProcessorUse;
use crate::{ProjectId, Unit};

/// A project that uses less than this, in percent of one core, does nothing worth staying awake for.
const BUSY: f32 = 2.0;

/// Since when projects have been doing nothing.
#[derive(Debug, Default)]
pub struct IdleTimes {
    processor: ProcessorUse,
    since: HashMap<ProjectId, Duration>,
}

impl IdleTimes {
    /// Take note of who used the processor since the last look. A project that was not there then, or
    /// was started again, begins to count now.
    pub fn look<'a>(&mut self, units: impl Iterator<Item = &'a Unit> + Clone, now: Duration) {
        self.processor.look(units.clone(), now);
        let is_idle = |project| self.processor.shares.get(project).is_some_and(|&share| share < BUSY);
        let since = |project| self.since.get(project).copied().filter(|_| is_idle(project)).unwrap_or(now);
        self.since = units.map(|unit| (unit.project.clone(), since(&unit.project))).collect();
    }

    /// Begin to count anew for a project.
    pub fn restart(&mut self, project: &ProjectId, now: Duration) {
        self.since.insert(project.clone(), now);
    }

    /// How long a project has been doing nothing.
    pub fn time(&self, project: &ProjectId, now: Duration) -> Duration {
        self.since.get(project).map_or(Duration::ZERO, |&since| now.saturating_sub(since))
    }
}
