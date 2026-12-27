use std::time::Duration;

use crate::{ProjectId, Unit};

/// A project that uses less than this share of one core does nothing worth staying awake for.
const BUSY: f64 = 0.02;

/// How long projects have been doing nothing.
#[derive(Debug, Default)]
pub struct IdleTimes {
    looked_at: Duration,
    projects: Vec<Idle>,
}

#[derive(Debug)]
struct Idle {
    project: ProjectId,
    cgroup_id: u64,
    cpu_usec: u64,
    since: Duration,
}

impl IdleTimes {
    /// Take note of who used the processor since the last look. A project that was not there then, or
    /// was started again, begins to count now.
    pub fn look<'a>(&mut self, units: impl Iterator<Item = &'a Unit>, now: Duration) {
        let passed = now.saturating_sub(self.looked_at).as_micros() as f64;
        self.looked_at = now;
        let before = std::mem::take(&mut self.projects);
        self.projects = units
            .map(|unit| {
                let since = before
                    .iter()
                    .find(|idle| idle.project == unit.project && idle.cgroup_id == unit.cgroup_id)
                    .filter(|idle| (unit.cpu_usec.saturating_sub(idle.cpu_usec) as f64) < BUSY * passed)
                    .map_or(now, |idle| idle.since);
                Idle {
                    project: unit.project.clone(),
                    cgroup_id: unit.cgroup_id,
                    cpu_usec: unit.cpu_usec,
                    since,
                }
            })
            .collect();
    }

    /// Begin to count anew for a project.
    pub fn restart(&mut self, project: &ProjectId, now: Duration) {
        if let Some(idle) = self.projects.iter_mut().find(|idle| idle.project == *project) {
            idle.since = now;
        }
    }

    /// How long a project has been doing nothing.
    pub fn time(&self, project: &ProjectId, now: Duration) -> Duration {
        let idle = self.projects.iter().find(|idle| idle.project == *project);
        idle.map_or(Duration::ZERO, |idle| now.saturating_sub(idle.since))
    }
}
