use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
    time::Duration,
};

use crate::{
    Exit, Overview, Port, Project, Unit,
    traits::{Folders, Probe},
};

/// Everything the rules need to build an [`Overview`].
pub struct Facts<'a> {
    /// Processes, ports, laptop numbers and process details.
    pub probe: &'a dyn Probe,
    /// What the folders of the laptop say.
    pub folders: &'a dyn Folders,
    /// The saved projects.
    pub projects: &'a [Project],
    /// Names for ports without a project.
    pub port_names: &'a BTreeMap<Port, String>,
    /// The projects that Kennel runs now.
    pub units: &'a [Unit],
    /// Processor use per project since the previous look, in percent of one core.
    pub unit_cpu: &'a HashMap<crate::ProjectId, f32>,
    /// Projects whose last run ended badly.
    pub failures: &'a [Exit],
    /// Visitors per port, for the ports of dev servers outside Kennel.
    pub visitors: &'a BTreeMap<Port, u32>,
    /// The user who runs Kennel.
    pub uid: u32,
    /// The user's home folder.
    pub home: &'a Path,
}

/// A dev server must run at least this long before it can count as left running.
pub const LEFT_RUNNING_AFTER: Duration = Duration::from_secs(120);

/// Put the facts together into one picture.
pub fn assemble(_facts: &Facts<'_>) -> Overview {
    todo!("rules")
}
