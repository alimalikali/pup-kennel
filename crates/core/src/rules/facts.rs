use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
    time::Duration,
};

use super::{
    groups::{self, AppProcesses, groups, owners},
    headline::first_sentence,
    holders::port_rows,
    look::Look,
    projects::views,
    strays::Strays,
};
use crate::{
    Exit, Overview, Port, Project, Snapshot, Unit,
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

/// The processes of the app that the picture lists by this name.
pub fn app_processes(facts: &Facts<'_>, name: &str) -> Option<AppProcesses> {
    let look = Look::new(facts);
    let owners = owners(&look, &Strays::find(&look));
    groups::app_processes(&look, &owners, name)
}

/// Put the facts together into one picture.
pub fn assemble(facts: &Facts<'_>) -> Overview {
    let look = Look::new(facts);
    let strays = Strays::find(&look);
    let owners = owners(&look, &strays);
    let ports = port_rows(&look, &strays, &owners);
    let groups = groups(&look, &strays, &owners);
    let projects = views(&look, &strays.list, &ports);
    let Snapshot { taken_at, machine, .. } = facts.probe.snapshot();
    let strays = strays.list;
    let headline = first_sentence(machine, &groups, &strays);
    Overview { taken_at: *taken_at, headline, machine: machine.clone(), projects, strays, ports, groups }
}
