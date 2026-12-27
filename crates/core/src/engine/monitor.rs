use std::{path::PathBuf, sync::Arc, time::Duration};

use super::{
    eyes::{Eyes, Past},
    saved::SavedProjects,
    steady::Steady,
};
use crate::{
    Overview, Port, ProjectId, Stray, Unit, rules,
    store::{ProjectStore, StoreError},
    traits::{Clock, Probe, ProbeError, Supervisor, SupervisorError, SystemClock},
};

/// Time between two counts of visitors. They only tell whether a dev server was left running.
const VISITORS_AFTER: Duration = Duration::from_secs(5);
/// Time between two looks at how long the logs are.
const LOGS_AFTER: Duration = Duration::from_secs(60);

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
    /// When the logs were last kept short, or when the first look was.
    logs_at: Option<Duration>,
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
            logs_at: None,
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
    /// projects failed. Rates such as processor use are 0 in it. Later looks ask systemd only after a
    /// project's processes vanished, and count visitors only while there are dev servers outside
    /// Kennel, at most every five seconds. No look calls a dev server left running before its
    /// visitors were counted. Once a minute, a look also cuts the logs that grew too long.
    pub fn look(&mut self) -> Result<Overview, LookError> {
        let (overview, mistake) = self.look_past_mistakes()?;
        mistake.map_or(Ok(overview), |mistake| Err(mistake.into()))
    }

    /// The same, but a mistake in the file of the saved projects doesn't end it. The projects from before
    /// count then, and the mistake comes along.
    pub fn look_past_mistakes(&mut self) -> Result<(Overview, Option<StoreError>), LookError> {
        let now = self.clock.now();
        self.eyes.refresh(now)?;
        let units = self.supervisor.units()?;
        let mistake = self.saved.refresh().err();
        self.past.processor.look(units.iter(), now);
        self.learn_how_projects_ended(&units);
        self.keep_logs_short(&units, now);
        if self.stray_ports.is_empty() {
            self.past.visitors.clear();
        } else if self.visitors_at.is_none_or(|then| now.saturating_sub(then) >= VISITORS_AFTER) {
            self.count_visitors(now);
        }
        let mut overview = self.eyes.assemble(self.saved.last(), &units, &self.past);
        self.stray_ports = overview.strays.iter().flat_map(|stray| &stray.ports).copied().collect();
        // Somebody may stop what this look calls left running, so it must not be a guess.
        let is_guess = |stray: &Stray| {
            stray.left_running && stray.ports.iter().any(|port| !self.past.visitors.contains_key(port))
        };
        if overview.strays.iter().any(is_guess) {
            self.count_visitors(now);
            overview = self.eyes.assemble(self.saved.last(), &units, &self.past);
        }
        let sentences = rules::sentences(&overview.machine, &overview.groups, &overview.strays);
        if let Some(sentence) = self.sentence.choose(sentences) {
            overview.headline = sentence;
        }
        Ok((overview, mistake))
    }

    /// Say that a project failed to start. The next look asks systemd about it: it may have started and ended
    /// between two looks, so that none of them saw it run.
    pub fn expect_failure(&mut self) {
        self.is_curious = true;
    }

    /// Ask systemd only when there may be news, because that is slow.
    fn learn_how_projects_ended(&mut self, units: &[Unit]) {
        let running: Vec<ProjectId> = units.iter().map(|unit| unit.project.clone()).collect();
        let before = std::mem::replace(&mut self.running, running);
        let ended: Vec<ProjectId> = before.into_iter().filter(|id| !self.running.contains(id)).collect();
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

    /// The watcher does this too, but it runs only while projects sleep or may fall asleep.
    fn keep_logs_short(&mut self, units: &[Unit], now: Duration) {
        if now.saturating_sub(*self.logs_at.get_or_insert(now)) < LOGS_AFTER {
            return;
        }
        self.logs_at = Some(now);
        for unit in units {
            // A log that is too long is no reason to see nothing. The next minute tries again.
            let _ = self.supervisor.trim_log(&unit.project);
        }
    }

    /// Count who is connected to the dev servers outside Kennel.
    fn count_visitors(&mut self, now: Duration) {
        self.visitors_at = Some(now);
        match self.eyes.probe.visitors(&self.stray_ports) {
            Ok(visitors) => self.past.visitors = visitors,
            // The last count is better than none. Where there is none, somebody may be connected.
            Err(_) => {
                for &port in &self.stray_ports {
                    self.past.visitors.entry(port).or_insert(1);
                }
            }
        }
    }
}
