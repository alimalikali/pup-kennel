use std::{collections::HashMap, time::Duration};

use crate::{ProjectId, Unit};

/// Over a shorter time, a moment of work looks like a full core.
const SHORTEST: Duration = Duration::from_millis(100);

/// How much of the processor each running project uses, from the time it used between two looks.
#[derive(Debug, Default)]
pub struct ProcessorUse {
    looked_at: Option<Duration>,
    before: HashMap<ProjectId, (u64, u64)>,
    /// In percent of one core. A project that was started since the look before has no share yet.
    pub shares: HashMap<ProjectId, f32>,
}

impl ProcessorUse {
    /// Work out the shares since the last look. After a very short time they stay as they are.
    pub fn look<'a>(&mut self, units: impl Iterator<Item = &'a Unit> + Clone, now: Duration) {
        let passed = self.looked_at.map(|then| now.saturating_sub(then));
        if passed.is_some_and(|passed| passed < SHORTEST) {
            return;
        }
        let share = |unit: &Unit| {
            let (cgroup_id, before) = *self.before.get(&unit.project)?;
            let used = Duration::from_micros(unit.cpu_usec.saturating_sub(before));
            (cgroup_id == unit.cgroup_id)
                .then(|| 100.0 * used.as_secs_f32() / passed.unwrap_or_default().as_secs_f32())
        };
        self.shares = units.clone().filter_map(|unit| Some((unit.project.clone(), share(unit)?))).collect();
        self.before = units.map(|unit| (unit.project.clone(), (unit.cgroup_id, unit.cpu_usec))).collect();
        self.looked_at = Some(now);
    }
}
