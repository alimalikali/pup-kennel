use std::{collections::HashMap, mem, time::Duration};

use crate::{ProjectId, Unit};

/// Even a dev server that nobody uses works for a moment now and then, so a single second says nothing
/// about it.
const WINDOW: Duration = Duration::from_secs(60);
/// A project that uses less processor time than this in a [`WINDOW`], 2% of one core, does nothing worth
/// staying awake for.
const BUSY: Duration = Duration::from_millis(1200);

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
    /// When the current window began, and how much processor time the project had used until then.
    window: (Duration, u64),
}

impl Idle {
    fn begin(unit: &Unit, now: Duration) -> Self {
        Self { since: now, cgroup_id: unit.cgroup_id, window: (now, unit.cpu_usec) }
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
                let mut idle = known.unwrap_or_else(|| Idle::begin(unit, now));
                let (began, used_before) = idle.window;
                if Duration::from_micros(unit.cpu_usec.saturating_sub(used_before)) >= BUSY {
                    idle = Idle::begin(unit, now);
                } else if now.saturating_sub(began) >= WINDOW {
                    idle.window = (now, unit.cpu_usec);
                }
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
