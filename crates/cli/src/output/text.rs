//! What people read: one line per project, dev server or port.

use std::{
    path::Path,
    time::{Duration, SystemTime},
};

use kennel_core::{
    Battery, BatteryState, HolderKind, Machine, Origin, Overview, Port, PortRow, ProjectState, ProjectView,
    Reach, Stray, Usage,
    words::{ago, bytes, duration, exit_reason, one_line, percent, rate},
};

use super::{
    page::Tone,
    table::{Cell, Table, number, text},
};

/// How many programs `kennel status` lists.
const MOST_GROUPS: usize = 12;

/// The saved projects. Processor use is shown only when it was measured.
pub fn projects(overview: &Overview, home: &Path, with_processor: bool) -> Table {
    let mut table = Table::default();
    for view in &overview.projects {
        let (state, tone) = state(&view.state);
        let runs =
            !matches!(view.state, ProjectState::Off | ProjectState::Failed(_) | ProjectState::FolderMissing);
        let port = view.ports.first().copied().or(view.project.port);
        table.row([
            text(one_line(&view.project.name), Tone::Strong),
            text(state, tone),
            text(port.map(|port| format!("port {port}")).unwrap_or_default(), Tone::Plain),
            processor(view.cpu, runs && with_processor),
            memory(view.memory, runs),
            text(detail(view, home, overview.taken_at), Tone::Quiet),
        ]);
    }
    table
}

fn state(state: &ProjectState) -> (&'static str, Tone) {
    match state {
        ProjectState::Off => ("off", Tone::Quiet),
        ProjectState::Starting => ("starting", Tone::Awake),
        ProjectState::Awake => ("awake", Tone::Awake),
        ProjectState::Asleep => ("asleep", Tone::Asleep),
        ProjectState::Elsewhere(_) => ("running", Tone::Awake),
        ProjectState::Failed(_) => ("failed", Tone::Warning),
        ProjectState::FolderMissing => ("no folder", Tone::Warning),
    }
}

/// What else there is to say about a project, the same as in the window.
fn detail(view: &ProjectView, home: &Path, now: SystemTime) -> String {
    let project = &view.project;
    let command = one_line(&project.command);
    match &view.state {
        ProjectState::Off => match (&view.port_taken_by, project.port) {
            (Some(holder), Some(port)) => format!("port {port} is taken by {}", one_line(&holder.name)),
            _ => command,
        },
        ProjectState::Starting => command,
        ProjectState::Awake => match for_how_long(view.since, now) {
            Some(time) => format!("for {time}, {command}"),
            None => command,
        },
        ProjectState::Asleep => match view.ports.first().copied().or(project.port) {
            Some(port) => format!("wakes when you open localhost:{port}"),
            None => command,
        },
        ProjectState::Elsewhere(origin) => started_by(origin, view.since, now, &command),
        ProjectState::Failed(reason) => format!("ended by itself ({})", one_line(&exit_reason(reason))),
        ProjectState::FolderMissing => format!("there is no folder at {}", folder(&project.dir, home)),
    }
}

/// Dev servers outside Kennel.
pub fn strays<'a>(strays: impl Iterator<Item = &'a Stray>, now: SystemTime, with_processor: bool) -> Table {
    let mut table = Table::default();
    for stray in strays {
        let command = one_line(&stray.command);
        let detail = match &stray.origin {
            Origin::Unknown if stray.left_running => match for_how_long(Some(stray.since), now) {
                Some(time) => format!("its terminal is gone, running for {time}, {command}"),
                None => format!("its terminal is gone, {command}"),
            },
            origin => started_by(origin, Some(stray.since), now, &command),
        };
        let (state, tone) =
            if stray.left_running { ("left running", Tone::Warning) } else { ("running", Tone::Awake) };
        table.row([
            text(one_line(&stray.name), Tone::Strong),
            text(state, tone),
            text(stray.ports.first().map(|port| format!("port {port}")).unwrap_or_default(), Tone::Plain),
            processor(stray.cpu, with_processor),
            memory(stray.memory, true),
            text(detail, Tone::Quiet),
        ]);
    }
    table
}

fn started_by(origin: &Origin, since: Option<SystemTime>, now: SystemTime, command: &str) -> String {
    match origin {
        Origin::Agent(agent) => {
            let when = since.map(|since| format!(" {}", ago(since, now))).unwrap_or_default();
            format!("started by {agent}{when}, {command}")
        }
        Origin::Terminal => format!("in a terminal, {command}"),
        Origin::App(name) => format!("in {}, {command}", one_line(name)),
        Origin::Unknown => format!("outside Kennel, {command}"),
    }
}

/// Every port in use.
pub fn ports(overview: &Overview) -> Table {
    let mut table = Table::default();
    for row in &overview.ports {
        let is_left_running =
            |key| overview.strays.iter().any(|stray| stray.key == key && stray.left_running);
        let (kind, tone) = match row.holder.kind {
            HolderKind::Project(_) => ("project", Tone::Awake),
            HolderKind::Stray(key) if is_left_running(key) => ("left running", Tone::Warning),
            HolderKind::Stray(_) => ("dev server", Tone::Awake),
            HolderKind::App(_) => ("app", Tone::Plain),
            HolderKind::System { .. } => ("system", Tone::Quiet),
        };
        let reach = if row.reach == Reach::Network { "open to your network" } else { "" };
        table.row([
            number(row.port.to_string(), Tone::Strong),
            text(holder(row), Tone::Plain),
            text(kind, tone),
            text(reach, Tone::Quiet),
        ]);
    }
    table
}

/// Who holds a port, with the name that was saved for it.
fn holder(row: &PortRow) -> String {
    let name = one_line(&row.holder.name);
    match row.label.as_deref().map(one_line) {
        Some(label) if !label.is_empty() && !label.eq_ignore_ascii_case(&name) => format!("{name} ({label})"),
        _ => name,
    }
}

/// Such as `Port 3000 is free` or `Ports 3000, 3001 and 3002 are free`.
pub fn free(ports: &[Port]) -> String {
    match ports {
        [port] => format!("Port {port} is free"),
        ports => format!("Ports {} are free", listed(ports)),
    }
}

/// Such as `3000, 3001 and 3002`.
fn listed(ports: &[Port]) -> String {
    let Some((last, first)) = ports.split_last() else { return String::new() };
    let first: Vec<String> = first.iter().map(ToString::to_string).collect();
    if first.is_empty() { last.to_string() } else { format!("{} and {last}", first.join(", ")) }
}

/// The laptop as a whole, one reading per line. What the laptop doesn't have is left out.
pub fn readings(machine: &Machine) -> Table {
    let mut table = Table::default();
    let mut reading = |name: &str, value: String| {
        table.row([text(name, Tone::Quiet), text(value, Tone::Plain)]);
    };
    reading("Processor", format!("{} of {} cores", percent(machine.cpu), machine.cores));
    let used = |part: Usage| format!("{} of {} used", bytes(part.used), bytes(part.total));
    reading("Memory", used(machine.memory));
    if machine.swap.total > 0 {
        reading("Swap", used(machine.swap));
    }
    let (disk, network) = (machine.disk_traffic, machine.network);
    if machine.disk.total > 0 {
        let free = format!("{} of {} free", bytes(machine.disk.free()), bytes(machine.disk.total));
        reading("Disk", format!("{free}, {} read, {} written", rate(disk.incoming), rate(disk.outgoing)));
    }
    reading("Network", format!("{} in, {} out", rate(network.incoming), rate(network.outgoing)));
    if let Some(degrees) = machine.temperature {
        reading("Temperature", format!("{degrees:.0} °C"));
    }
    if let Some(battery) = machine.battery {
        reading("Battery", charge(battery));
    }
    table
}

fn charge(battery: Battery) -> String {
    let left = battery.left.map(duration);
    let doing = match (battery.state, left) {
        (BatteryState::Discharging, Some(left)) => format!(", {left} left"),
        (BatteryState::Discharging, None) => String::new(),
        (BatteryState::Charging, Some(left)) => format!(", full in {left}"),
        (BatteryState::Charging, None) => ", charging".to_owned(),
        (BatteryState::Idle, _) => ", plugged in".to_owned(),
    };
    let watts = battery.watts.filter(|watts| *watts >= 0.1);
    let power = watts.map(|watts| format!(", {watts:.1} watts")).unwrap_or_default();
    format!("{}%{doing}{power}", battery.percent)
}

/// Who uses the memory, the biggest first. The small ones share one line.
pub fn groups(overview: &Overview) -> Table {
    let mut table = Table::default();
    let (shown, rest) = overview.groups.split_at(overview.groups.len().min(MOST_GROUPS));
    let mut row = |name: String, tone, size, cpu, processes: usize| {
        let processes = if processes == 1 { "1 process".into() } else { format!("{processes} processes") };
        table.row([
            text(name, tone),
            memory(size, true),
            processor(cpu, true),
            number(processes, Tone::Quiet),
        ]);
    };
    for group in shown {
        row(one_line(&group.name), Tone::Strong, group.memory, group.cpu, group.processes);
    }
    if !rest.is_empty() {
        let (size, cpu) =
            (rest.iter().map(|group| group.memory).sum(), rest.iter().map(|group| group.cpu).sum());
        let processes = rest.iter().map(|group| group.processes).sum();
        row(format!("{} more", rest.len()), Tone::Plain, size, cpu, processes);
    }
    table
}

/// A path with `~` for the home folder.
pub fn folder(path: &Path, home: &Path) -> String {
    let text = match path.strip_prefix(home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    };
    one_line(&text)
}

fn processor(cpu: f32, is_measured: bool) -> Cell {
    number(if is_measured { format!("processor {}", percent(cpu)) } else { String::new() }, Tone::Plain)
}

fn memory(size: u64, runs: bool) -> Cell {
    number(if runs { bytes(size) } else { String::new() }, Tone::Plain)
}

/// How long something runs. `None` during the first minute.
fn for_how_long(since: Option<SystemTime>, now: SystemTime) -> Option<String> {
    let time = since.and_then(|since| now.duration_since(since).ok())?;
    (time >= Duration::from_secs(60)).then(|| duration(time))
}
