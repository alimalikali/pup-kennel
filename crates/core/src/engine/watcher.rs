use std::{
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};

use crate::{
    store::ProjectStore,
    traits::{Clock, Probe, ProbeError, Supervisor, SupervisorError, VisitSensor},
};

/// Looks after sleeping projects: wakes them on a visit, gives their memory back after a while, and
/// puts projects with automatic sleep to bed.
///
/// It runs as a small service of its own (`kennel watch`) and ends when there is nothing to look after.
pub struct Watcher {
    _store: ProjectStore,
    _supervisor: Arc<dyn Supervisor>,
    _sensor: Box<dyn VisitSensor>,
    _probe: Box<dyn Probe>,
    _clock: Box<dyn Clock>,
    _timing: WatcherTiming,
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
            round: Duration::from_secs(1),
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
        Self {
            _store: store,
            _supervisor: supervisor,
            _sensor: sensor,
            _probe: probe,
            _clock: clock,
            _timing: timing,
        }
    }

    /// Look after projects until nothing sleeps and no awake project has automatic sleep, or until
    /// `stop` becomes true.
    ///
    /// However it ends, no project stays frozen: a frozen project without a watcher would hang for
    /// everybody who opens it.
    pub fn run(self, _stop: &AtomicBool) -> Result<(), WatchError> {
        todo!("engine")
    }
}
