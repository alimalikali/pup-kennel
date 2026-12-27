use std::time::Duration;

use super::{
    holders::is_for_container,
    look::Look,
    ports::{is_for_visitors, main_first},
};
use crate::{Listener, Port, PortRow, Project, ProjectState, ProjectView, Stray, Unit};

/// A project without a saved port counts as awake after this time. Until then it may still end with an
/// error.
const SETTLED_AFTER: Duration = Duration::from_secs(3);

/// What every saved project is doing.
pub fn views(look: &Look<'_>, strays: &[Stray], rows: &[PortRow]) -> Vec<ProjectView> {
    look.facts
        .projects
        .iter()
        .map(|project| {
            let unit = look.facts.units.iter().find(|unit| unit.project == project.id);
            let stray = strays.iter().find(|stray| stray.saved_as.as_ref() == Some(&project.id));
            match (unit, stray) {
                (Some(unit), _) => running(look, project, unit),
                (None, Some(stray)) => elsewhere(project, stray),
                (None, None) => stopped(look, project, rows),
            }
        })
        .collect()
}

fn running(look: &Look<'_>, project: &Project, unit: &Unit) -> ProjectView {
    let is_own = |listener| look.unit_behind(listener).is_some_and(|owner| owner.project == unit.project);
    let listeners = look.listeners().iter();
    let mut ports: Vec<Port> =
        listeners.filter(|listener| is_own(listener)).map(|listener| listener.port).collect();
    let opens_own = ports.iter().any(|&port| is_for_visitors(port, project.port));
    let in_containers = is_in_containers(project, unit, look.listeners());
    // Docker is not always seen as the holder. But when the project opens a port itself, somebody else may
    // have taken the saved one.
    let by_containers = project.port.filter(|&port| {
        let mut holders = look.listeners().iter().filter(|listener| listener.port == port);
        in_containers && holders.any(|listener| !opens_own || is_for_container(listener))
    });
    ports.extend(by_containers);
    main_first(&mut ports, project.port, &project.command);
    let taken_at = look.facts.probe.snapshot().taken_at;
    let places = unit.pids.iter().filter_map(|&pid| look.tree.place(pid));
    let since = places.map(|place| look.at(place).started_at).min().unwrap_or(taken_at);
    let is_settled = taken_at.duration_since(since).unwrap_or_default() >= SETTLED_AFTER;
    let is_open = opens_own || by_containers.is_some() || (project.port.is_none() && is_settled);
    let state = match (unit.frozen, is_open) {
        (true, _) => ProjectState::Asleep,
        (false, true) => ProjectState::Awake,
        (false, false) => ProjectState::Starting,
    };
    ProjectView {
        project: project.clone(),
        state,
        ports,
        since: Some(since),
        cpu: look.facts.unit_cpu.get(&project.id).copied().unwrap_or(0.0),
        memory: unit.memory,
        swapped: unit.swapped,
        port_taken_by: None,
    }
}

/// Whether the servers of a running project are in containers, which run outside its unit.
///
/// A script can start containers without a word of it in the command. Then Docker holds the saved port, and
/// the project opens none itself.
pub fn is_in_containers(project: &Project, unit: &Unit, listeners: &[Listener]) -> bool {
    let is_docker = |listener: &Listener| Some(listener.port) == project.port && is_for_container(listener);
    let is_own = |listener: &Listener| {
        listener.cgroup_id == unit.cgroup_id && is_for_visitors(listener.port, project.port)
    };
    project.uses_containers() || (listeners.iter().any(is_docker) && !listeners.iter().any(is_own))
}

fn elsewhere(project: &Project, stray: &Stray) -> ProjectView {
    ProjectView {
        project: project.clone(),
        state: ProjectState::Elsewhere(stray.origin.clone()),
        ports: stray.ports.clone(),
        since: Some(stray.since),
        cpu: stray.cpu,
        memory: stray.memory,
        swapped: 0,
        port_taken_by: None,
    }
}

fn stopped(look: &Look<'_>, project: &Project, rows: &[PortRow]) -> ProjectView {
    let failure = look.facts.failures.iter().find(|exit| exit.project == project.id);
    let state = match failure {
        _ if !look.facts.folders.exists(&project.dir) => ProjectState::FolderMissing,
        Some(exit) => ProjectState::Failed(exit.reason.clone()),
        None => ProjectState::Off,
    };
    let taken = rows.iter().find(|row| Some(row.port) == project.port);
    ProjectView {
        project: project.clone(),
        state,
        ports: Vec::new(),
        since: None,
        cpu: 0.0,
        memory: 0,
        swapped: 0,
        port_taken_by: taken.map(|row| row.holder.clone()),
    }
}
