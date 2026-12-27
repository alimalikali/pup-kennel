use std::{path::PathBuf, sync::Arc, time::Duration};

use super::{
    eyes::{Eyes, Past},
    saved::SavedProjects,
    steady::Steady,
};
use crate::{
    Overview, Port, ProjectId, Unit, rules,
    store::{ProjectStore, StoreError},
    traits::{Clock, Probe, ProbeError, Supervisor, SupervisorError, SystemClock},
};

/// Time between two counts of visitors. They only tell whether a dev server was left running.
const VISITORS_AFTER: Duration = Duration::from_secs(5);

/// Looks at the laptop again and again and keeps what the next look needs, such as earlier processor
/// times.
pub struct Monitor {
    eyes: Eyes,
    supervisor: Arc<dyn Supervisor>,
    saved: SavedProjects,
    clock: Box<dyn Clock>,
    past: Past,
    has_looked: bool,
    /// The projects that ran at the last look.
    running: Vec<ProjectId>,
    /// Whether to ask systemd at the next look how projects ended.
    is_curious: bool,
    /// The ports of dev servers outside Kennel at the last look.
    stray_ports: Vec<Port>,
    visitors_at: Option<Duration>,
    sentence: Steady,
}

/// A look failed. The previous [`Overview`] is still the best one there is.
#[derive(Debug, thiserror::Error)]
pub enum LookError {
    /// The kernel did not answer.
    #[error(transparent)]
    Probe(#[from] ProbeError),
    /// The projects Kennel runs could not be listed.
    #[error(transparent)]
    Supervisor(#[from] SupervisorError),
    /// The saved projects could not be read.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl Monitor {
    /// A monitor that has not looked yet.
    pub fn new(
        probe: Box<dyn Probe>,
        supervisor: Arc<dyn Supervisor>,
        store: ProjectStore,
        uid: u32,
        home: PathBuf,
    ) -> Self {
        Self {
            eyes: Eyes::new(probe, uid, home),
            supervisor,
            saved: SavedProjects::new(store),
            clock: Box::new(SystemClock::default()),
            past: Past::default(),
            has_looked: false,
            running: Vec::new(),
            is_curious: false,
            stray_ports: Vec::new(),
            visitors_at: None,
            sentence: Steady::default(),
        }
    }

    #[cfg(test)]
    pub(super) fn with_clock(self, clock: impl Clock + 'static) -> Self {
        Self { clock: Box::new(clock), ..self }
    }

    /// Look at everything and put it together.
    ///
    /// The first look must be fast, because the window waits for it: it does not ask systemd why
    /// projects failed and does not count visitors. Rates such as processor use are 0 in it.
    /// Later looks ask systemd only after a project's processes vanished, and count visitors only
    /// while there are dev servers outside Kennel, at most every five seconds.
    pub fn look(&mut self) -> Result<Overview, LookError> {
        let now = self.clock.now();
        self.eyes.refresh(now)?;
        let units = self.supervisor.units()?;
        self.saved.refresh()?;
        self.past.processor.look(units.iter(), now);
        self.learn_how_projects_ended(&units);
        self.count_visitors(now);
        let mut overview = self.eyes.assemble(self.saved.last(), &units, &self.past);
        self.stray_ports = overview.strays.iter().flat_map(|stray| &stray.ports).copied().collect();
        let sentences = rules::sentences(&overview.machine, &overview.groups, &overview.strays);
        if let Some(sentence) = self.sentence.choose(sentences) {
            overview.headline = sentence;
        }
        Ok(overview)
    }

    /// Ask systemd only when there may be news, because that is slow.
    fn learn_how_projects_ended(&mut self, units: &[Unit]) {
        let running: Vec<ProjectId> = units.iter().map(|unit| unit.project.clone()).collect();
        let before = std::mem::replace(&mut self.running, running);
        let ended: Vec<ProjectId> = before.into_iter().filter(|id| !self.running.contains(id)).collect();
        // A new run makes the end of the last one unimportant.
        self.past.failures.retain(|exit| !self.running.contains(&exit.project));
        let has_news = !ended.is_empty() || self.is_curious;
        // The second look learns what happened before the first one.
        self.is_curious = !self.has_looked;
        self.has_looked = true;
        if !has_news {
            return;
        }
        // Without an answer, a project that failed is shown as off.
        if let Ok(failures) = self.supervisor.failures() {
            // systemd may hear a moment after the kernel that a project ended, so a missing reason is
            // asked for once more.
            self.is_curious = ended.iter().any(|id| failures.iter().all(|exit| exit.project != *id));
            self.past.failures = failures;
        }
    }

    fn count_visitors(&mut self, now: Duration) {
        if self.stray_ports.is_empty() {
            self.past.visitors.clear();
            return;
        }
        if self.visitors_at.is_none_or(|then| now.saturating_sub(then) >= VISITORS_AFTER) {
            self.visitors_at = Some(now);
            // Without an answer, the last count is better than none.
            if let Ok(visitors) = self.eyes.probe.visitors(&self.stray_ports) {
                self.past.visitors = visitors;
            }
        }
    }
}
