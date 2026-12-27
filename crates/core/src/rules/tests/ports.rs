use std::{collections::BTreeMap, net::IpAddr};

use super::{
    laptops::{self, LEDGERLY, NODE},
    look, look_with,
};
use crate::{
    HolderKind, PortRow, ProcessKey, Reach,
    testing::{FakeFolders, FakeLinux, UID, port, project},
};

fn rows(linux: &FakeLinux) -> Vec<PortRow> {
    look(linux, &[project("Ledgerly", "npm run dev", 3000)]).ports
}

/// The name of the holder and the command that closes the port, for a service that listens on port 81.
fn service(uid: u32, cgroup: &str) -> (String, Option<String>) {
    let linux = FakeLinux::new();
    linux.listen_as_service(81, uid, cgroup);
    let row = rows(&linux).remove(0);
    let HolderKind::System { stop_command } = row.holder.kind else { panic!("{row:?}") };
    (row.holder.name, stop_command)
}

fn key(pid: u32) -> ProcessKey {
    ProcessKey { pid, start_ticks: u64::from(pid) * 100 }
}

#[test]
fn a_port_belongs_to_a_project_a_dev_server_an_app_or_the_system() {
    let linux = laptops::run_by_kennel();
    linux.process(7000, 900, "Discord").exe("/usr/share/discord/Discord");
    linux.process(7001, 7000, "Discord");
    linux.listen(7001, 6463).listen_as_service(5432, 112, "/system.slice/postgresql.service");
    let rows = rows(&linux);
    let found: Vec<_> =
        rows.into_iter().map(|row| (row.port.get(), row.holder.name, row.holder.kind)).collect();
    let stop_command = Some("sudo systemctl stop postgresql".to_owned());
    assert_eq!(
        found,
        [
            (3000, "Ledgerly".to_owned(), HolderKind::Project(project("Ledgerly", "", None).id)),
            (3001, "ledgerly".to_owned(), HolderKind::Stray(key(6000))),
            (5432, "PostgreSQL".to_owned(), HolderKind::System { stop_command }),
            (6463, "Discord".to_owned(), HolderKind::App(key(7000))),
        ]
    );
}

#[test]
fn a_port_of_a_project_is_known_by_its_group_or_by_its_holder() {
    for (cgroup_id, is_held) in [(77_000, false), (0, true), (1, true)] {
        let linux = laptops::run_by_kennel();
        let mut state = linux.state();
        state.units[0].pids.truncate(if is_held { 2 } else { 0 });
        state.snapshot.listeners[0].cgroup_id = cgroup_id;
        if !is_held {
            state.snapshot.listeners[0].holders.clear();
        }
        drop(state);
        let row = rows(&linux).remove(0);
        assert!(matches!(row.holder.kind, HolderKind::Project(_)), "{cgroup_id}: {row:?}");
    }
}

#[test]
fn a_dev_server_that_is_a_saved_project_has_the_name_of_the_project() {
    let row = rows(&laptops::npm_in_a_terminal()).remove(0);
    assert_eq!((row.holder.name.as_str(), row.holder.kind), ("Ledgerly", HolderKind::Stray(key(3000))));
}

#[test]
fn both_kinds_of_addresses_make_one_row() {
    for (addresses, reach) in [
        (vec!["127.0.0.1", "::1"], Reach::ThisLaptop),
        (vec!["127.0.0.53", "::ffff:127.0.0.1"], Reach::ThisLaptop),
        (vec!["127.0.0.1", "::"], Reach::Network),
        (vec!["192.168.1.20", "::1"], Reach::Network),
    ] {
        let linux = FakeLinux::new();
        linux.process(3000, 900, "node").args(&["node", "server.js"]).exe(NODE).cwd(LEDGERLY);
        for (listener, address) in addresses.iter().enumerate() {
            linux.listen(3000, 3000);
            linux.state().snapshot.listeners[listener].address = address.parse::<IpAddr>().unwrap();
        }
        let rows = rows(&linux);
        assert_eq!((rows.len(), rows[0].reach), (1, reach), "{addresses:?}");
    }
}

#[test]
fn two_holders_of_one_port_are_two_rows() {
    let linux = laptops::npm_in_a_terminal();
    linux.listen_as_service(3000, 0, "/system.slice/docker.service");
    let names: Vec<String> = rows(&linux).into_iter().map(|row| row.holder.name).collect();
    assert_eq!(names, ["Ledgerly", "Docker"]);
}

#[test]
fn services_have_the_names_that_people_know() {
    let docker = "docker stop $(docker ps -q --filter publish=81)";
    for (cgroup, name, command) in [
        ("/system.slice/postgresql.service", "PostgreSQL", "sudo systemctl stop postgresql"),
        (
            "/system.slice/system-postgresql.slice/postgresql@16-main.service",
            "PostgreSQL",
            "sudo systemctl stop postgresql@16-main",
        ),
        ("/system.slice/mariadb.service", "MariaDB", "sudo systemctl stop mariadb"),
        ("/system.slice/redis-server.service", "Redis", "sudo systemctl stop redis-server"),
        ("/system.slice/cups.service", "Printing", "sudo systemctl stop cups"),
        ("/system.slice/snap.cups.cupsd.service", "Printing", "sudo systemctl stop snap.cups.cupsd"),
        ("/system.slice/docker.service", "Docker", docker),
        ("/system.slice/my-tool.service", "my-tool", "sudo systemctl stop my-tool"),
        (r"/system.slice/a\x2db.service", r"a\x2db", r"sudo systemctl stop 'a\x2db'"),
        ("/user.slice/user-1001.slice/session-3.scope", "A system program", "sudo fuser -k 81/tcp"),
        ("", "A system program", "sudo fuser -k 81/tcp"),
    ] {
        assert_eq!(service(0, cgroup), (name.to_owned(), Some(command.to_owned())), "{cgroup}");
    }
    let container = format!("/system.slice/docker-{}.scope", "0123456789abcdef".repeat(4));
    assert_eq!(service(0, &container), ("Docker".into(), Some("docker stop 0123456789ab".into())));
}

#[test]
fn nothing_that_would_break_the_laptop_is_suggested() {
    for (cgroup, name) in [
        ("/init.scope", "Linux"),
        ("/system.slice/systemd-resolved.service", "Linux DNS"),
        ("/system.slice/dbus-broker.service", "dbus-broker"),
        ("/system.slice/NetworkManager.service", "NetworkManager"),
        ("/system.slice/x;reboot.service", "x;reboot"),
        ("/system.slice/$(reboot).service", "$(reboot)"),
    ] {
        assert_eq!(service(0, cgroup), (name.to_owned(), None), "{cgroup}");
    }
}

#[test]
fn a_holder_that_cannot_be_seen_still_has_a_row() {
    assert_eq!(service(1001, "").0, "Another user's program");
    assert_eq!(service(UID, "").0, "One of your programs");
    let linux = laptops::npm_in_a_terminal();
    linux.state().snapshot.processes.retain(|process| process.key.pid != 3003);
    let row = rows(&linux).remove(0);
    assert_eq!(row.holder.name, "One of your programs", "it ended during the look");
    assert!(matches!(row.holder.kind, HolderKind::System { .. }));
}

#[test]
fn an_applet_of_the_desktop_is_an_app_and_never_a_dev_server() {
    let overview = look(&laptops::desktop(), &[]);
    assert_eq!(overview.strays, []);
    let found: Vec<_> = overview.ports.into_iter().map(|row| (row.holder.name, row.holder.kind)).collect();
    assert_eq!(
        found,
        [
            ("MintUpdate".to_owned(), HolderKind::App(key(1100))),
            ("Chrome".to_owned(), HolderKind::App(key(1101))),
        ]
    );
}

#[test]
fn the_desktop_itself_is_not_offered_for_closing() {
    let linux = laptops::desktop();
    linux.listen(1001, 8088).listen(900, 8089);
    let rows = rows(&linux);
    let named = |number: u16| rows.iter().find(|row| row.port == port(number)).map(|row| row.holder.clone());
    for (number, name) in [(8088, "Cinnamon"), (8089, "Linux")] {
        let holder = named(number).unwrap();
        assert_eq!((holder.name.as_str(), holder.kind), (name, HolderKind::System { stop_command: None }));
    }
}

#[test]
fn a_port_shows_the_name_that_was_saved_for_it() {
    let names = BTreeMap::from([(port(5432), "data\nbase".to_owned())]);
    let overview = look_with(&laptops::services(), &[], &names, &FakeFolders);
    let labels: Vec<_> = overview.ports.iter().map(|row| (row.port.get(), row.label.as_deref())).collect();
    assert_eq!(labels, [(53, None), (5432, Some("data base")), (6379, None)]);
}
