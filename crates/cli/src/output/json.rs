//! What other programs read. `docs/CLI.md` promises these names, so they have types of their own: a new
//! name in the core changes nothing here.

use std::time::{SystemTime, UNIX_EPOCH};

use kennel_core::{
    AppGroup, Battery, BatteryState, GroupKind, HolderKind, Mood, Origin, Overview, PortRow, ProjectState,
    ProjectView, Reach, Stray, Topic, Usage, words::exit_reason,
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

/// The answer to `kennel leftovers --json`.
#[derive(Debug, Serialize)]
pub struct Leftovers {
    leftovers: Vec<Leftover>,
}

#[derive(Debug, Serialize)]
struct Leftover {
    name: String,
    folder: String,
    command: String,
    ports: Vec<u16>,
    started_by: Option<String>,
    since: u64,
    memory: u64,
    processor: f32,
    processes: usize,
}

/// The answer to `kennel status --json`.
#[derive(Debug, Serialize)]
pub struct Status {
    headline: Headline,
    cores: u16,
    processor: f32,
    memory: Room,
    swap: Room,
    disk: Room,
    disk_traffic: DiskTraffic,
    network: Network,
    temperature: Option<f32>,
    battery: Option<Charge>,
    groups: Vec<Group>,
}

#[derive(Debug, Serialize)]
struct Headline {
    mood: &'static str,
    topic: &'static str,
    text: String,
}

#[derive(Debug, Serialize)]
struct Room {
    used: u64,
    total: u64,
}

#[derive(Debug, Serialize)]
struct DiskTraffic {
    read: u64,
    written: u64,
}

#[derive(Debug, Serialize)]
struct Network {
    received: u64,
    sent: u64,
}

#[derive(Debug, Serialize)]
struct Charge {
    percent: u8,
    state: &'static str,
    watts: Option<f32>,
    seconds_left: Option<u64>,
}

#[derive(Debug, Serialize)]
struct Group {
    name: String,
    kind: &'static str,
    memory: u64,
    processor: f32,
    processes: usize,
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

impl From<&Overview> for Leftovers {
    fn from(overview: &Overview) -> Self {
        let left_running = overview.strays.iter().filter(|stray| stray.left_running);
        Self { leftovers: left_running.map(leftover).collect() }
    }
}

impl From<&Overview> for Status {
    fn from(overview: &Overview) -> Self {
        let machine = &overview.machine;
        let (disk, network) = (machine.disk_traffic, machine.network);
        Self {
            headline: headline(&overview.headline),
            cores: machine.cores,
            processor: tenths(machine.cpu),
            memory: machine.memory.into(),
            swap: machine.swap.into(),
            disk: machine.disk.into(),
            disk_traffic: DiskTraffic { read: disk.incoming, written: disk.outgoing },
            network: Network { received: network.incoming, sent: network.outgoing },
            temperature: machine.temperature.map(tenths),
            battery: machine.battery.map(charge),
            groups: overview.groups.iter().map(group).collect(),
        }
    }
}

impl From<Usage> for Room {
    fn from(usage: Usage) -> Self {
        Self { used: usage.used, total: usage.total }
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

fn leftover(stray: &Stray) -> Leftover {
    Leftover {
        name: stray.name.clone(),
        folder: stray.dir.display().to_string(),
        command: stray.command.clone(),
        ports: numbers(&stray.ports),
        started_by: started_by(&stray.origin),
        since: seconds(stray.since),
        memory: stray.memory,
        processor: tenths(stray.cpu),
        processes: stray.processes.len(),
    }
}

fn headline(headline: &kennel_core::Headline) -> Headline {
    let mood = match headline.mood {
        Mood::Calm => "calm",
        Mood::Watch => "watch",
        Mood::Strained => "strained",
    };
    let topic = match headline.topic {
        Topic::Memory => "memory",
        Topic::Processor => "processor",
        Topic::Heat => "heat",
        Topic::Disk => "disk",
        Topic::Battery => "battery",
        Topic::LeftRunning => "left-running",
    };
    Headline { mood, topic, text: headline.text.clone() }
}

fn charge(battery: Battery) -> Charge {
    let state = match battery.state {
        BatteryState::Discharging => "discharging",
        BatteryState::Charging => "charging",
        BatteryState::Idle => "idle",
    };
    let seconds_left = battery.left.map(|time| time.as_secs());
    Charge { percent: battery.percent, state, watts: battery.watts.map(tenths), seconds_left }
}

fn group(group: &AppGroup) -> Group {
    let kind = match group.kind {
        GroupKind::Project(_) => "project",
        GroupKind::Stray(_) => "dev-server",
        GroupKind::App => "app",
        GroupKind::System => "system",
    };
    let (name, memory, processes) = (group.name.clone(), group.memory, group.processes);
    Group { name, kind, memory, processor: tenths(group.cpu), processes }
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
