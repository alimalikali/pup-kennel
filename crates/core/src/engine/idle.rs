use std::{collections::HashMap, mem, time::Duration};

use crate::{ProjectId, Unit};

/// One fiftieth of a core, 2%. A project that uses less does nothing worth staying awake for.
const SHARE: u32 = 50;
/// Even a dev server that nobody uses works for a moment now and then. So it may save up its share and use
/// it at once, but not more than what comes together in a minute.
const SAVINGS: Duration = Duration::from_millis(1200);

/// Since when projects have been doing nothing.
#[derive(Debug, Default)]
pub struct IdleTimes {
    projects: HashMap<ProjectId, Idle>,
}

#[derive(Debug)]
struct Idle {
    since: Duration,
    /// Tells one run of a project from the next.
    cgroup_id: u64,
    /// When the last look was, and how much processor time the project had used until then.
    seen: (Duration, u64),
    /// How much processor time it may use now without being busy. It begins with nothing, so work counts
    /// when it happens and never later.
    saved_up: Duration,
}

impl Idle {
    fn begin(unit: &Unit, now: Duration) -> Self {
        Self { since: now, cgroup_id: unit.cgroup_id, seen: (now, unit.cpu_usec), saved_up: Duration::ZERO }
    }

    fn look(self, unit: &Unit, now: Duration) -> Self {
        let (before, used_before) = self.seen;
        let used = Duration::from_micros(unit.cpu_usec.saturating_sub(used_before));
        let saved_up = (self.saved_up + now.saturating_sub(before) / SHARE).min(SAVINGS);
        match saved_up.checked_sub(used).filter(|left| !left.is_zero()) {
            Some(left) => Self { seen: (now, unit.cpu_usec), saved_up: left, ..self },
            None => Self::begin(unit, now),
        }
    }
}

impl IdleTimes {
    /// Take note of who used the processor since the last look. A project that was not there then, or
    /// was started again, begins to count now.
    pub fn look<'a>(&mut self, units: impl Iterator<Item = &'a Unit>, now: Duration) {
        let mut before = mem::take(&mut self.projects);
        self.projects = units
            .map(|unit| {
                let known = before.remove(&unit.project).filter(|idle| idle.cgroup_id == unit.cgroup_id);
                let idle = known.map_or_else(|| Idle::begin(unit, now), |idle| idle.look(unit, now));
                (unit.project.clone(), idle)
            })
            .collect();
    }

    /// Begin to count anew for a project.
    pub fn restart(&mut self, project: &ProjectId, now: Duration) {
        if let Some(idle) = self.projects.get_mut(project) {
            idle.since = now;
        }
    }

    /// How long a project has been doing nothing.
    pub fn time(&self, project: &ProjectId, now: Duration) -> Duration {
        self.projects.get(project).map_or(Duration::ZERO, |idle| now.saturating_sub(idle.since))
    }
}
