use std::{collections::BTreeMap, path::PathBuf, time::Duration};

use super::{folders::KnownFolders, processor::ProcessorUse};
use crate::{
    Exit, Overview, Port, Unit,
    rules::{Facts, assemble},
    store::Saved,
    traits::{Probe, ProbeError},
};

/// Sees the laptop: what the kernel says, and what the folders of projects say.
pub struct Eyes {
    pub probe: Box<dyn Probe>,
    folders: KnownFolders,
    uid: u32,
    home: PathBuf,
}

/// What only somebody knows who looked before.
#[derive(Default)]
pub struct Past {
    pub processor: ProcessorUse,
    pub failures: Vec<Exit>,
    pub visitors: BTreeMap<Port, u32>,
}

impl Eyes {
    pub fn new(probe: Box<dyn Probe>, uid: u32, home: PathBuf) -> Self {
        Self { probe, folders: KnownFolders::new(home.clone()), uid, home }
    }

    /// Read processes and ports again.
    pub fn refresh(&mut self, now: Duration) -> Result<(), ProbeError> {
        self.folders.forget_old(now);
        self.probe.refresh()
    }

    /// Put the last refresh together with everything else that is known.
    pub fn assemble(&self, saved: &Saved, units: &[Unit], past: &Past) -> Overview {
        assemble(&Facts {
            probe: &*self.probe,
            folders: &self.folders,
            projects: &saved.projects,
            port_names: &saved.port_names,
            units,
            unit_cpu: &past.processor.shares,
            failures: &past.failures,
            visitors: &past.visitors,
            uid: self.uid,
            home: &self.home,
        })
    }
}
