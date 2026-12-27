//! `kennel watch`, the service that looks after sleeping projects.
//!
//! It is the only part of Kennel that stays in the background, and it ends when nothing sleeps.

use std::sync::{Arc, atomic::AtomicBool};

use kennel_core::{
    engine::{Watcher, WatcherTiming},
    traits::SystemClock,
};
use kennel_probe::{KernelProbe, KernelVisitSensor};
use kennel_runner::WatcherLock;
use signal_hook::{
    consts::{SIGINT, SIGTERM},
    flag,
};

use crate::{
    commands::sleep::wake_all,
    exit::{Exit, Failure},
    output::page::Page,
    wiring::Parts,
};

/// Look after sleeping projects until there are none. Does nothing when somebody else does it already.
pub fn watch(parts: &Parts, page: &mut Page) -> Result<(), Failure> {
    let unusable = |error| Failure::new(Exit::Failed, format!("The watcher could not start: {error}"));
    let Some(lock) = WatcherLock::take(&parts.paths).map_err(unusable)? else { return Ok(()) };
    let stop = Arc::new(AtomicBool::new(false));
    for signal in [SIGTERM, SIGINT] {
        flag::register(signal, Arc::clone(&stop)).map_err(unusable)?;
    }
    match watcher(parts, lock) {
        Ok(watcher) => Ok(watcher.run(&stop)?),
        Err(problem) => {
            // Nobody would notice the visitors of a project that sleeps now.
            let woken = wake_all(&parts.supervisor, page);
            Failure::all([Some(problem), woken.err()].into_iter().flatten().collect())
        }
    }
}

fn watcher(parts: &Parts, mut lock: WatcherLock) -> Result<Watcher, Failure> {
    let (store, supervisor) = (parts.store.clone(), Arc::clone(&parts.supervisor));
    let may_end = move || lock.try_exit(|| !Watcher::is_needed(&store, &*supervisor));
    let watcher = Watcher::new(
        parts.store.clone(),
        Arc::clone(&parts.supervisor),
        Box::new(KernelVisitSensor::new()?),
        Box::new(KernelProbe::new()?),
        Box::new(SystemClock::default()),
        WatcherTiming::default(),
    );
    Ok(watcher.with_exit_check(Box::new(may_end)))
}
