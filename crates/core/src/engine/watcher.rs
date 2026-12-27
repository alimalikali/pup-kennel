use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use super::{idle::IdleTimes, saved::SavedProjects};
use crate::{
    Port, Project, ProjectId, Unit,
    rules::guests,
    store::ProjectStore,
    traits::{Clock, Probe, ProbeError, Supervisor, SupervisorError, VisitSensor},
};

/// How often a question is asked again before the missing answer counts as an error. Everybody is woken
/// then, so one hiccup must not be enough.
const RETRIES: usize = 3;
/// Time between two tries.
const RETRY_PAUSE: Duration = Duration::from_millis(100);
/// Time between two looks for visitors of awake projects. It reads the whole laptop, so not every round.
const VISITOR_CHECK: Duration = Duration::from_secs(5);
/// Time between two looks at the size of logs.
const LOG_CHECK: Duration = Duration::from_secs(60);

/// Looks after sleeping projects: wakes them on a visit, gives their memory back after a while, and
/// puts projects with automatic sleep to bed.
///
/// It runs as a small service of its own (`kennel watch`) and ends when there is nothing to look after.
pub struct Watcher {
    saved: SavedProjects,
    supervisor: Arc<dyn Supervisor>,
    sensor: Box<dyn VisitSensor>,
    probe: Box<dyn Probe>,
    clock: Box<dyn Clock>,
    timing: WatcherTiming,
    may_end: Box<dyn FnMut() -> bool + Send>,
    naps: Vec<Nap>,
    idle: IdleTimes,
    /// Whether a running project has automatic sleep.
    has_drowsy: bool,
    next_visitor_check: Duration,
    next_log_check: Duration,
}

/// A sleeping project that the sensor looks after.
struct Nap {
    project: ProjectId,
    cgroup_id: u64,
    cpu_usec: u64,
    since: Duration,
    reclaimed: bool,
    /// Somebody wants to reach it, so it has to wake up.
    is_visited: bool,
}

/// How often the watcher looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WatcherTiming {
    /// Time between two checks for visitors of sleeping projects.
    pub visit: Duration,
    /// Time between two checks of which projects run, sleep, or are due for automatic sleep.
    pub round: Duration,
    /// How long a project sleeps before its memory is given back. A short nap stays instant.
    pub reclaim_after: Duration,
    /// How long the watcher stays when there is nothing to look after, so that a project that is
    /// about to be frozen does not miss it.
    pub linger: Duration,
}

impl Default for WatcherTiming {
    fn default() -> Self {
        Self {
            visit: Duration::from_millis(50),
            round: Duration::from_millis(250),
            reclaim_after: Duration::from_secs(60),
            linger: Duration::from_secs(10),
        }
    }
}

/// The watcher had to give up. Every sleeping project was woken first.
#[derive(Debug, thiserror::Error)]
pub enum WatchError {
    /// The kernel did not answer.
    #[error(transparent)]
    Probe(#[from] ProbeError),
    /// systemd did not answer.
    #[error(transparent)]
    Supervisor(#[from] SupervisorError),
}

impl Watcher {
    /// Put the parts together.
    pub fn new(
        store: ProjectStore,
        supervisor: Arc<dyn Supervisor>,
        sensor: Box<dyn VisitSensor>,
        probe: Box<dyn Probe>,
        clock: Box<dyn Clock>,
        timing: WatcherTiming,
    ) -> Self {
        let now = clock.now();
        Self {
            saved: SavedProjects::new(store),
            supervisor,
            sensor,
            probe,
            clock,
            timing,
            may_end: Box::new(|| true),
            naps: Vec::new(),
            idle: IdleTimes::default(),
            has_drowsy: false,
            next_visitor_check: now,
            next_log_check: now + LOG_CHECK,
        }
    }

    /// Ask this before ending because there is nothing to look after. `false` means that somebody is
    /// about to need the watcher, so it stays and asks again after the next round.
    #[must_use]
    pub fn with_exit_check(self, check: Box<dyn FnMut() -> bool + Send>) -> Self {
        Self { may_end: check, ..self }
    }

    /// Whether a project sleeps or waits for automatic sleep now. When that can't be told, there may be
    /// one.
    ///
    /// Made for the exit check: ask this while nobody else can put a project to sleep.
    pub fn is_needed(store: &ProjectStore, supervisor: &dyn Supervisor) -> bool {
        let (Ok(units), Ok(saved)) = (supervisor.units(), store.load()) else { return true };
        let is_drowsy = |unit: &Unit| drowsy_after(&saved.projects, unit).is_some();
        units.iter().any(|unit| unit.frozen || is_drowsy(unit))
    }

    /// Look after projects until nothing sleeps and no awake project has automatic sleep, or until
    /// `stop` becomes true.
    ///
    /// However it ends, no project stays frozen: a frozen project without a watcher would hang for
    /// everybody who opens it.
    pub fn run(mut self, stop: &AtomicBool) -> Result<(), WatchError> {
        let watched = self.watch(stop);
        let woken = self.wake_everybody();
        watched.and(woken.map_err(WatchError::from))
    }

    fn watch(&mut self, stop: &AtomicBool) -> Result<(), WatchError> {
        let mut next_round = self.clock.now();
        let mut free_since = None;
        while !stop.load(Ordering::Relaxed) {
            // Before the round, because a round may tell the sensor to begin anew.
            self.answer_visitors()?;
            let now = self.clock.now();
            if now >= next_round {
                self.round(now)?;
                next_round = now + self.timing.round;
                if !self.naps.is_empty() || self.has_drowsy {
                    free_since = None;
                } else if now.saturating_sub(*free_since.get_or_insert(now)) >= self.timing.linger
                    && (self.may_end)()
                {
                    return Ok(());
                }
            }
            let round = next_round.saturating_sub(self.clock.now());
            self.clock.pause(if self.naps.is_empty() { round } else { round.min(self.timing.visit) });
        }
        Ok(())
    }

    /// Wake the projects somebody wants to reach.
    fn answer_visitors(&mut self) -> Result<(), WatchError> {
        if self.naps.is_empty() {
            return Ok(());
        }
        let visited = patiently(&*self.clock, || self.sensor.visited())?;
        self.naps.retain_mut(|nap| {
            nap.is_visited |= visited.contains(&nap.project);
            // The sensor tells some visits only once, so one that could not be answered is kept here.
            let sleeps_on = !nap.is_visited || !is_awake(&self.supervisor.wake(&nap.project));
            if !sleeps_on {
                self.sensor.release(&nap.project);
            }
            sleeps_on
        });
        Ok(())
    }

    /// Find out who fell asleep, woke up or ended, and who should sleep.
    fn round(&mut self, now: Duration) -> Result<(), WatchError> {
        // With a mistake in the file, the projects from before count. Whoever changes the file sees the
        // mistake in the window and in the terminal.
        let _ = self.saved.refresh();
        let mut units = patiently(&*self.clock, || self.supervisor.units())?;
        self.put_to_bed(&mut units, now);
        self.look_after(&units, now)?;
        self.give_memory_back(now);
        if now >= self.next_log_check {
            self.next_log_check = now + LOG_CHECK;
            for unit in units.iter().filter(|unit| !unit.frozen) {
                // A log that is too long is no reason to end. The next check tries again.
                let _ = self.supervisor.trim_log(&unit.project);
            }
        }
        Ok(())
    }

    /// Let the sensor look after everybody who sleeps, and after nobody else.
    fn look_after(&mut self, units: &[Unit], now: Duration) -> Result<(), WatchError> {
        self.naps.retain(|nap| {
            let sleeps_on = units.iter().any(|unit| unit.frozen && nap.is_of(unit));
            if !sleeps_on {
                self.sensor.release(&nap.project);
            }
            sleeps_on
        });
        for unit in units.iter().filter(|unit| unit.frozen) {
            let nap = self.naps.iter_mut().find(|nap| nap.is_of(unit));
            // The processor time of a sleeping project stands still. When it moved, somebody woke the
            // project for a moment, and it may have visitors that the sensor does not know.
            if nap.as_ref().is_some_and(|nap| nap.cpu_usec == unit.cpu_usec) {
                continue;
            }
            patiently(&*self.clock, || self.sensor.attend(&unit.project, unit.cgroup_id))?;
            match nap {
                Some(nap) => nap.cpu_usec = unit.cpu_usec,
                None => self.naps.push(Nap {
                    project: unit.project.clone(),
                    cgroup_id: unit.cgroup_id,
                    cpu_usec: unit.cpu_usec,
                    since: now,
                    reclaimed: false,
                    is_visited: false,
                }),
            }
        }
        Ok(())
    }

    fn give_memory_back(&mut self, now: Duration) {
        for nap in self.naps.iter_mut().filter(|nap| !nap.reclaimed) {
            if now.saturating_sub(nap.since) >= self.timing.reclaim_after {
                nap.reclaimed = true;
                // It only saves memory. The project sleeps just as well without it.
                let _ = self.supervisor.reclaim(&nap.project);
            }
        }
    }

    /// Automatic sleep.
    fn put_to_bed(&mut self, units: &mut [Unit], now: Duration) {
        let mut drowsy: Vec<(&mut Unit, Duration)> = units
            .iter_mut()
            .filter(|unit| !unit.frozen)
            .filter_map(|unit| {
                let limit = drowsy_after(&self.saved.last().projects, unit)?;
                Some((unit, limit))
            })
            .collect();
        self.has_drowsy = !drowsy.is_empty();
        self.idle.look(drowsy.iter().map(|(unit, _)| &**unit), now);
        if drowsy.is_empty() || now < self.next_visitor_check {
            return;
        }
        self.next_visitor_check = now + VISITOR_CHECK;
        let units: Vec<&Unit> = drowsy.iter().map(|(unit, _)| &**unit).collect();
        let free = self.without_visitors(&units);
        for (unit, limit) in &mut drowsy {
            if !free.contains(&unit.cgroup_id) {
                self.idle.restart(&unit.project, now);
            } else if self.idle.time(&unit.project, now) >= *limit {
                let guests = guests(&*self.probe, unit);
                let is_alone = guests.is_empty() || self.supervisor.spare(&unit.project, &guests).is_ok();
                unit.frozen = is_alone && self.supervisor.sleep(&unit.project).is_ok();
                // Whoever wakes it, even in the next moment, gets the whole time again. And when it can't
                // sleep, whatever is in the way will not be gone soon.
                self.idle.restart(&unit.project, now);
            }
        }
    }

    /// Which of these projects listen on a port and have no visitor now, by their cgroup numbers.
    ///
    /// A project that does not listen can't be visited, so nobody could wake it either. And while the
    /// kernel does not answer, somebody may be connected.
    fn without_visitors(&mut self, units: &[&Unit]) -> Vec<u64> {
        if self.probe.refresh().is_err() {
            return Vec::new();
        }
        let listeners = self.probe.snapshot().listeners.iter();
        let doors: Vec<(u64, Port)> = listeners
            .filter(|listener| units.iter().any(|unit| unit.cgroup_id == listener.cgroup_id))
            .map(|listener| (listener.cgroup_id, listener.port))
            .collect();
        let ports: Vec<Port> = doors.iter().map(|(_, port)| *port).collect();
        // A project that is connected to itself has no visitor. But a browser that it opened is inside, too,
        // and somebody may look at the page there.
        let closed: Vec<u64> = units
            .iter()
            .filter(|unit| guests(&*self.probe, unit).is_empty())
            .map(|unit| unit.cgroup_id)
            .collect();
        let Ok(visitors) = self.probe.visitors_from_outside(&ports, &closed) else { return Vec::new() };
        let is_visited = |port: &Port| visitors.get(port).is_some_and(|&count| count > 0);
        let doors_of = |id: u64| doors.iter().filter(move |(owner, _)| *owner == id).map(|(_, port)| port);
        let is_free = |id: &u64| doors_of(*id).next().is_some() && !doors_of(*id).any(is_visited);
        units.iter().map(|unit| unit.cgroup_id).filter(is_free).collect()
    }

    /// Wake everybody, also when one of them does not wake up.
    fn wake_everybody(&self) -> Result<(), SupervisorError> {
        let mut asleep: Vec<ProjectId> = match patiently(&*self.clock, || self.supervisor.units()) {
            Ok(units) => units.into_iter().filter(|unit| unit.frozen).map(|unit| unit.project).collect(),
            Err(_) => self.naps.iter().map(|nap| nap.project.clone()).collect(),
        };
        patiently(&*self.clock, || {
            let mut problem = Ok(());
            asleep.retain(|project| {
                let woken = self.supervisor.wake(project);
                let sleeps_on = !is_awake(&woken);
                if sleeps_on {
                    problem = woken;
                }
                sleeps_on
            });
            problem
        })
    }
}

impl Nap {
    fn is_of(&self, unit: &Unit) -> bool {
        self.project == unit.project && self.cgroup_id == unit.cgroup_id
    }
}

/// How long a running project must be idle before it is put to sleep. `None` when it never is.
fn drowsy_after(projects: &[Project], unit: &Unit) -> Option<Duration> {
    let project = projects.iter().find(|project| project.id == unit.project)?;
    let minutes = project.auto_sleep_minutes.filter(|_| project.can_sleep())?;
    Some(Duration::from_secs(60 * u64::from(minutes.get())))
}

/// Whether a project is awake after somebody tried to wake it. One that is gone needs no waking.
fn is_awake(woken: &Result<(), SupervisorError>) -> bool {
    matches!(woken, Ok(()) | Err(SupervisorError::NotRunning(_)))
}

/// Ask again a few times before a missing answer counts.
fn patiently<T, E>(clock: &dyn Clock, mut ask: impl FnMut() -> Result<T, E>) -> Result<T, E> {
    for _ in 0..RETRIES {
        if let Ok(answer) = ask() {
            return Ok(answer);
        }
        clock.pause(RETRY_PAUSE);
    }
    ask()
}
