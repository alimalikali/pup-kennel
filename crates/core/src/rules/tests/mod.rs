mod commands;
mod families;
mod groups;
mod guests;
mod headline;
mod invariants;
mod laptops;
mod ports;
mod projects;
mod speed;
mod strays;

use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
};

use super::{Facts, assemble};
use crate::{
    Overview, Port, Project, Stray,
    testing::{FakeFolders, FakeLinux, HOME, UID},
    traits::{Folders, Probe},
};

/// What Kennel says about a pretend laptop with these saved projects.
fn look(linux: &FakeLinux, projects: &[Project]) -> Overview {
    look_with(linux, projects, &BTreeMap::new(), &FakeFolders)
}

fn look_with(
    linux: &FakeLinux,
    projects: &[Project],
    port_names: &BTreeMap<Port, String>,
    folders: &dyn Folders,
) -> Overview {
    let mut probe = linux.probe();
    probe.refresh().unwrap();
    let state = linux.state();
    let (units, failures, visitors) = (state.units.clone(), state.failures.clone(), state.visitors.clone());
    drop(state);
    let unit_cpu: HashMap<_, _> =
        units.iter().map(|unit| (unit.project.clone(), unit.cpu_usec as f32)).collect();
    assemble(&Facts {
        probe: &probe,
        folders,
        projects,
        port_names,
        units: &units,
        unit_cpu: &unit_cpu,
        failures: &failures,
        visitors: &visitors,
        uid: UID,
        home: Path::new(HOME),
    })
}

fn pids(stray: &Stray) -> Vec<u32> {
    let mut pids: Vec<u32> = stray.processes.iter().map(|key| key.pid).collect();
    pids.sort_unstable();
    pids
}

fn numbers(ports: &[Port]) -> Vec<u16> {
    ports.iter().map(|port| port.get()).collect()
}
