//! Waiting for a project to come up, and for a port to become free.

use std::time::Duration;

use super::{Kennel, Ready, StartError};
use crate::{
    ExitReason, Port, Project, ProjectId,
    rules::is_for_visitors,
    traits::{Probe, ProbeError, SupervisorError},
};

/// Many dev servers take the next free port when theirs is taken. Some open a port for something else
/// first, so another port counts only when nothing came after it for this time, and nobody was busy.
const OTHER_PORT_AFTER: Duration = Duration::from_millis(1500);
/// A project without a saved port that ran for this time does not need one.
const WITHOUT_PORT_AFTER: Duration = Duration::from_secs(3);
/// Longest time between two looks at the whole laptop.
const LOOK_AFTER: Duration = Duration::from_millis(250);
/// systemd hears a moment after the kernel that a project ended, and only it knows how.
const NEWS_AFTER: Duration = Duration::from_millis(300);
/// How many lines of its output explain why a project ended.
const LAST_LINES: usize = 12;

impl Kennel {
    /// Wait until a started project listens on a port, or runs for three seconds if it has no saved
    /// port. Fails as soon as its command ends.
    pub fn wait_until_ready(&self, id: &ProjectId, at_most: Duration) -> Result<Ready, StartError> {
        let project = self.project(id)?;
        let start = self.clock.now();
        let mut seen: Option<(u64, Duration)> = None;
        let mut ports: Vec<Port> = Vec::new();
        let mut calm_since = start;
        let mut work = (0, start);
        loop {
            let now = self.clock.now();
            let passed = now.saturating_sub(start);
            let Some(unit) = self.unit(id)? else { return Err(self.why_it_ended(project)) };
            // Nobody opens a port without using the processor, so most looks at the whole laptop can be
            // left out while a project waits for something. Containers do their work elsewhere.
            let is_same = |(cpu_usec, at)| cpu_usec == unit.cpu_usec && now.saturating_sub(at) < LOOK_AFTER;
            if !seen.is_some_and(is_same) {
                seen = Some((unit.cpu_usec, now));
                let open: Vec<Port> = self.look(|_, overview| {
                    let view = overview.projects.into_iter().find(|view| view.project.id == *id);
                    let ports = view.map(|view| view.ports).unwrap_or_default().into_iter();
                    ports.filter(|&port| is_for_visitors(port, project.port)).collect()
                })?;
                if open != ports {
                    (ports, calm_since) = (open, now);
                }
            }
            let time = now.saturating_sub(work.1);
            if time >= LOOK_AFTER {
                if is_busy(unit.cpu_usec.saturating_sub(work.0), time) {
                    calm_since = now;
                }
                work = (unit.cpu_usec, now);
            }
            match (project.port, ports.first()) {
                (Some(saved), _) if ports.contains(&saved) => return Ok(Ready::On(saved)),
                (Some(_), Some(&other))
                    if now.saturating_sub(calm_since) >= OTHER_PORT_AFTER || passed >= at_most =>
                {
                    return Ok(Ready::On(other));
                }
                (None, Some(&first)) => return Ok(Ready::On(first)),
                (None, None) if passed >= WITHOUT_PORT_AFTER => return Ok(Ready::WithoutPort),
                _ if passed >= at_most => return Ok(Ready::StillStarting),
                _ => {}
            }
            let is_fresh = passed < Duration::from_secs(2);
            self.clock.pause(Duration::from_millis(if is_fresh { 25 } else { 100 }));
        }
    }

    fn why_it_ended(&self, project: Project) -> StartError {
        let reason = match self.exit_reason(&project.id) {
            Ok(reason) => reason,
            Err(problem) => return problem.into(),
        };
        // Without its last lines, the reason still helps.
        let last_lines = self.supervisor.log_tail(&project.id, LAST_LINES).unwrap_or_default();
        StartError::Ended { name: project.name, reason, last_lines }
    }

    /// How a project ended. Without a failure, it ended by itself and all was well.
    fn exit_reason(&self, id: &ProjectId) -> Result<ExitReason, SupervisorError> {
        let start = self.clock.now();
        loop {
            let failures = self.supervisor.failures()?;
            if let Some(exit) = failures.into_iter().find(|exit| exit.project == *id) {
                return Ok(exit.reason);
            }
            if self.clock.now().saturating_sub(start) >= NEWS_AFTER {
                return Ok(ExitReason::Code(0));
            }
            self.clock.pause(Duration::from_millis(50));
        }
    }

    /// Wait until nobody listens on a port, but not for ever.
    pub(super) fn wait_until_free(&self, port: Port) -> Result<(), ProbeError> {
        let start = self.clock.now();
        while self.is_open(port)? && self.clock.now().saturating_sub(start) < Self::PORT_RELEASE {
            self.clock.pause(Self::PORT_PAUSE);
        }
        Ok(())
    }

    fn is_open(&self, port: Port) -> Result<bool, ProbeError> {
        self.probe(|probe| probe.snapshot().listeners.iter().any(|listener| listener.port == port))
    }

    /// Look at the processes and ports alone.
    pub(super) fn probe<T>(&self, read: impl FnOnce(&dyn Probe) -> T) -> Result<T, ProbeError> {
        let mut eyes = self.eyes.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        eyes.refresh(self.clock.now())?;
        Ok(read(&*eyes.probe))
    }
}

/// Whether a project worked so much in this time that one of its servers may still be building. One that
/// waits for visitors uses far less than a fifth of a core.
fn is_busy(cpu_usec: u64, time: Duration) -> bool {
    Duration::from_micros(cpu_usec) >= time / 5
}
