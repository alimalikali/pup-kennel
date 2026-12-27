//! What other programs read. `docs/CLI.md` promises these names, so they have types of their own: a new
//! name in the core changes nothing here.

use std::time::{SystemTime, UNIX_EPOCH};

use kennel_core::{
    HolderKind, Origin, Overview, PortRow, ProjectState, ProjectView, Reach, words::exit_reason,
};
use serde::Serialize;

/// The answer to `kennel list --json`.
#[derive(Debug, Serialize)]
pub struct Projects {
    projects: Vec<Project>,
}

#[derive(Debug, Serialize)]
struct Project {
    id: String,
    name: String,
    folder: String,
    command: String,
    saved_port: Option<u16>,
    auto_sleep_minutes: Option<u16>,
    state: &'static str,
    detail: Option<String>,
    ports: Vec<u16>,
    url: Option<String>,
    since: Option<u64>,
    memory: u64,
    swap: u64,
    processor: f32,
    port_taken_by: Option<String>,
}

/// The answer to `kennel ports --json`.
#[derive(Debug, Serialize)]
pub struct Ports {
    ports: Vec<Port>,
}

#[derive(Debug, Serialize)]
struct Port {
    port: u16,
    holder: String,
    kind: &'static str,
    project: Option<String>,
    reach: &'static str,
    label: Option<String>,
    stop_command: Option<String>,
}

impl From<&Overview> for Projects {
    fn from(overview: &Overview) -> Self {
        Self { projects: overview.projects.iter().map(project).collect() }
    }
}

impl From<&Overview> for Ports {
    fn from(overview: &Overview) -> Self {
        Self { ports: overview.ports.iter().map(port).collect() }
    }
}

fn project(view: &ProjectView) -> Project {
    let (state, detail) = match &view.state {
        ProjectState::Off => ("off", None),
        ProjectState::Starting => ("starting", None),
        ProjectState::Awake => ("awake", None),
        ProjectState::Asleep => ("asleep", None),
        ProjectState::Elsewhere(origin) => ("elsewhere", started_by(origin)),
        ProjectState::Failed(reason) => ("failed", Some(exit_reason(reason))),
        ProjectState::FolderMissing => ("folder-missing", None),
    };
    let project = &view.project;
    Project {
        id: project.id.to_string(),
        name: project.name.clone(),
        folder: project.dir.display().to_string(),
        command: project.command.clone(),
        saved_port: project.port.map(Into::into),
        auto_sleep_minutes: project.auto_sleep_minutes.map(Into::into),
        state,
        detail,
        ports: numbers(&view.ports),
        url: view.ports.first().map(|port| format!("http://localhost:{port}")),
        since: view.since.map(seconds),
        memory: view.memory,
        swap: view.swapped,
        processor: tenths(view.cpu),
        port_taken_by: view.port_taken_by.as_ref().map(|holder| holder.name.clone()),
    }
}

fn port(row: &PortRow) -> Port {
    let (kind, project, stop_command) = match &row.holder.kind {
        HolderKind::Project(id) => ("project", Some(id.to_string()), None),
        HolderKind::Stray(_) => ("dev-server", None, None),
        HolderKind::App(_) => ("app", None, None),
        HolderKind::System { stop_command } => ("system", None, stop_command.clone()),
    };
    let reach = match row.reach {
        Reach::ThisLaptop => "this-laptop",
        Reach::Network => "network",
    };
    let (holder, label) = (row.holder.name.clone(), row.label.clone());
    Port { port: row.port.get(), holder, kind, project, reach, label, stop_command }
}

/// The name of the tool or the place that started something. `None` when nobody knows.
fn started_by(origin: &Origin) -> Option<String> {
    match origin {
        Origin::Agent(agent) => Some(agent.to_string()),
        Origin::Terminal => Some("a terminal".to_owned()),
        Origin::App(name) => Some(name.clone()),
        Origin::Unknown => None,
    }
}

fn numbers(ports: &[kennel_core::Port]) -> Vec<u16> {
    ports.iter().map(|port| port.get()).collect()
}

fn seconds(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

/// More digits would only pretend to know more.
fn tenths(percent: f32) -> f32 {
    (percent * 10.0).round() / 10.0
}
