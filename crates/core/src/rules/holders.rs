use super::{
    app_names::app_name,
    groups::{Owner, project_name, stray_name},
    look::Look,
    names,
    strays::Strays,
};
use crate::{Holder, HolderKind, Listener, PortRow, Reach, words};

/// Every port in use, lowest first, one row per port and holder.
pub fn port_rows(look: &Look<'_>, strays: &Strays, owners: &[Owner]) -> Vec<PortRow> {
    let mut rows: Vec<PortRow> = Vec::new();
    for listener in look.listeners() {
        // Servers often listen on `::ffff:127.0.0.1`, which is the same as `127.0.0.1`.
        let is_local = listener.address.to_canonical().is_loopback();
        let reach = if is_local { Reach::ThisLaptop } else { Reach::Network };
        let holder = holder(look, strays, owners, listener);
        if let Some(row) = rows.iter_mut().find(|row| row.port == listener.port && row.holder == holder) {
            row.reach = row.reach.max(reach);
            continue;
        }
        let label = look.facts.port_names.get(&listener.port).map(|name| words::one_line(name));
        rows.push(PortRow { port: listener.port, reach, holder, label });
    }
    rows.sort_by_key(|row| row.port);
    rows
}

fn holder(look: &Look<'_>, strays: &Strays, owners: &[Owner], listener: &Listener) -> Holder {
    if let Some(unit) = look.unit_behind(listener) {
        let kind = HolderKind::Project(unit.project.clone());
        return Holder { name: project_name(look, &unit.project), kind };
    }
    let mine = || look.holders(listener).filter(|&place| look.is_mine(place));
    if let Some(stray) = mine().find_map(|place| strays.of(place)) {
        return Holder { name: stray_name(look, stray), kind: HolderKind::Stray(stray.key) };
    }
    let app = mine().find_map(|place| match owners[place] {
        Owner::App(top) => Some(top),
        _ => None,
    });
    if let Some(top) = app {
        return Holder { name: app_name(look, top), kind: HolderKind::App(look.at(top).key) };
    }
    if let Some(place) = mine().next() {
        // Closing a port of the desktop would close everything that is open.
        let is_systemd = &*look.at(place).name == "systemd";
        let name = if is_systemd { "Linux".to_owned() } else { app_name(look, place) };
        return Holder { name, kind: HolderKind::System { stop_command: None } };
    }
    system_holder(listener, look.facts.uid)
}

/// A holder that the kernel hides. Its cgroup still tells which service of the system it is.
fn system_holder(listener: &Listener, uid: u32) -> Holder {
    let port = listener.port;
    let system = |name: &str, stop_command: Option<String>| Holder {
        name: name.to_owned(),
        kind: HolderKind::System { stop_command },
    };
    let path = listener.cgroup.as_deref().unwrap_or_default();
    if let Some(container) = container(path) {
        return system("Docker", Some(format!("docker stop {container}")));
    }
    if path == "/init.scope" {
        // systemd holds the ports of services that it starts at the first visit.
        let name = match port.get() {
            22 => "SSH",
            631 => "Printing",
            _ => "Linux",
        };
        return system(name, None);
    }
    if let Some((unit, base)) = service(path) {
        let name = names::service(base).map_or_else(|| words::one_line(unit), str::to_owned);
        let stop = if name == "Docker" {
            Some(format!("docker stop $(docker ps -q --filter publish={port})"))
        } else if names::is_vital(base) {
            None
        } else {
            stop_service(unit)
        };
        return system(&name, stop);
    }
    let name = match listener.uid {
        owner if owner == uid => "One of your programs",
        1000..=59_999 => "Another user's program",
        _ => "A system program",
    };
    system(name, Some(format!("sudo fuser -k {port}/tcp")))
}

/// Whether Docker holds a port for one of its containers.
pub fn is_for_container(listener: &Listener) -> bool {
    let path = listener.cgroup.as_deref().unwrap_or_default();
    container(path).is_some() || service(path).is_some_and(|(_, base)| names::service(base) == Some("Docker"))
}

/// The service of the system that a cgroup belongs to: its unit without the ending, and its short name.
fn service(path: &str) -> Option<(&str, &str)> {
    let unit = path.strip_prefix("/system.slice/")?.rsplit('/').next()?.strip_suffix(".service")?;
    let base = unit.strip_prefix("snap.").unwrap_or(unit).split(['@', '.']).next()?;
    Some((unit, base))
}

/// The short number of the container that a process runs in.
fn container(path: &str) -> Option<&str> {
    let last = path.rsplit('/').next()?;
    let id = match last.strip_prefix("docker-") {
        Some(id) => id.strip_suffix(".scope")?,
        None => path.strip_prefix("/docker/").map(|_| last)?,
    };
    id.get(..12).filter(|id| id.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

/// The command that stops a service, unless its name has characters that a shell would misread.
fn stop_service(unit: &str) -> Option<String> {
    let is_plain = |byte: u8| byte.is_ascii_alphanumeric() || b"@._:-".contains(&byte);
    if unit.bytes().all(is_plain) {
        Some(format!("sudo systemctl stop {unit}"))
    } else if unit.bytes().all(|byte| is_plain(byte) || byte == b'\\') {
        Some(format!("sudo systemctl stop '{unit}'"))
    } else {
        None
    }
}
