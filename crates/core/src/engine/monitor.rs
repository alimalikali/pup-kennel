use std::{path::PathBuf, sync::Arc};

use crate::{
    Overview,
    store::{ProjectStore, StoreError},
    traits::{Probe, ProbeError, Supervisor, SupervisorError},
};

/// Looks at the laptop again and again and keeps what the next look needs, such as earlier processor
/// times.
pub struct Monitor {
    _probe: Box<dyn Probe>,
    _supervisor: Arc<dyn Supervisor>,
    _store: ProjectStore,
    _uid: u32,
    _home: PathBuf,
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
        Self { _probe: probe, _supervisor: supervisor, _store: store, _uid: uid, _home: home }
    }

    /// Look at everything and put it together.
    ///
    /// The first look must be fast, because the window waits for it: it does not ask systemd why
    /// projects failed and does not count visitors. Rates such as processor use are 0 in it.
    /// Later looks ask systemd only after a project's processes vanished, and count visitors only
    /// while there are dev servers outside Kennel, at most every five seconds.
    pub fn look(&mut self) -> Result<Overview, LookError> {
        todo!("engine")
    }
}
