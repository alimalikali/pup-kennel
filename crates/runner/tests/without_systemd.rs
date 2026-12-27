//! What the supervisor says when systemd is not there, as in a container or a broken session.

#![allow(clippy::unwrap_used, reason = "these are tests")]

use std::{
    io::Read,
    os::unix::net::UnixListener,
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

use kennel_core::{
    Project,
    paths::Paths,
    testing,
    traits::{Stop, Supervisor, SupervisorError},
};
use kennel_runner::SystemdSupervisor;

struct Desk {
    folder: tempfile::TempDir,
    supervisor: SystemdSupervisor,
    project: Project,
}

/// A session whose bus is this socket.
fn desk() -> (Desk, UnixListener) {
    let folder = tempfile::tempdir().unwrap();
    let paths = Paths::resolve(|name| Some(folder.path().join(name))).unwrap();
    std::fs::create_dir(folder.path().join("XDG_RUNTIME_DIR")).unwrap();
    let bus = UnixListener::bind(folder.path().join("XDG_RUNTIME_DIR/bus")).unwrap();
    let mut project = testing::project("no-such-project-here", "sleep 1", None);
    project.dir = folder.path().into();
    let supervisor = SystemdSupervisor::new(&paths, PathBuf::from("/usr/bin/kennel"));
    (Desk { folder, supervisor, project }, bus)
}

#[test]
fn a_bus_that_hangs_up_is_named_and_nothing_is_written() {
    let (desk, bus) = desk();
    thread::spawn(move || {
        while let Ok((visitor, _)) = bus.accept() {
            drop(visitor);
        }
    });
    let error = desk.supervisor.start(&desk.project).unwrap_err();
    assert!(matches!(error, SupervisorError::Unavailable(_)), "{error:?}");
    assert!(!desk.supervisor.log_path(&desk.project.id).exists());
    assert!(matches!(desk.supervisor.failures(), Err(SupervisorError::Unavailable(_))));
    // What needs no systemd works.
    assert!(desk.supervisor.units().is_ok());
    assert_eq!(desk.supervisor.log_tail(&desk.project.id, 10).unwrap(), [""; 0]);
    desk.supervisor.forget(&desk.project.id).unwrap();
    drop(desk.folder);
}

#[test]
fn a_bus_that_never_answers_does_not_hold_kennel_up_for_ever() {
    let (desk, bus) = desk();
    thread::spawn(move || {
        let (mut visitor, _) = bus.accept().unwrap();
        let _ = visitor.read_to_end(&mut Vec::new());
    });
    let start = Instant::now();
    let error = desk.supervisor.start(&desk.project).unwrap_err();
    assert!(matches!(error, SupervisorError::Unavailable(_)), "{error:?}");
    assert!(start.elapsed() < Duration::from_secs(20));
}

#[test]
fn a_project_without_processes_is_not_running() {
    let (desk, _bus) = desk();
    let id = &desk.project.id;
    for answer in [
        desk.supervisor.stop(id, Stop::Gently),
        desk.supervisor.stop(id, Stop::Now),
        desk.supervisor.sleep(id),
        desk.supervisor.wake(id),
    ] {
        assert!(matches!(answer, Err(SupervisorError::NotRunning(_))), "{answer:?}");
    }
    desk.supervisor.reclaim(id).unwrap();
    desk.supervisor.trim_log(id).unwrap();
}
