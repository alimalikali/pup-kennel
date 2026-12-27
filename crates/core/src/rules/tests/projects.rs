use std::time::Duration;

use super::{laptops, look, numbers};
use crate::{
    Exit, ExitReason, HolderKind, Project, ProjectState, ProjectView, Unit,
    testing::{FakeLinux, project, sample_time},
};

/// A laptop where Kennel runs this project since some seconds with one process, number 5000.
fn running(project: &Project, seconds: u64) -> FakeLinux {
    let linux = FakeLinux::new();
    linux.process(5000, 900, "node").age(Duration::from_secs(seconds));
    linux.state().units.push(Unit {
        project: project.id.clone(),
        cgroup_id: 77_000,
        frozen: false,
        pids: vec![5000],
        memory: 200 << 20,
        swapped: 7 << 20,
        cpu_usec: 34,
    });
    linux
}

fn view(linux: &FakeLinux, project: &Project) -> ProjectView {
    look(linux, std::slice::from_ref(project)).projects.remove(0)
}

#[test]
fn a_project_is_awake_once_it_listens() {
    let ledgerly = project("Ledgerly", "npm run dev", 3000);
    let linux = running(&ledgerly, 60);
    assert_eq!(view(&linux, &ledgerly).state, ProjectState::Starting, "even after a minute");
    linux.listen(5000, 9229).listen(5000, 3001);
    let view = view(&linux, &ledgerly);
    assert_eq!(
        (&view.state, numbers(&view.ports)),
        (&ProjectState::Awake, vec![3001, 9229]),
        "also on another port"
    );
    assert_eq!((view.memory >> 20, view.swapped >> 20, view.cpu), (200, 7, 34.0));
    assert_eq!(view.since, Some(sample_time() - Duration::from_secs(60)));
}

#[test]
fn a_debugger_alone_does_not_make_a_project_awake() {
    let api = project("API", "nest start --debug --watch", 3000);
    let linux = running(&api, 60);
    linux.listen(5000, 9229);
    let view_now = view(&linux, &api);
    assert_eq!((view_now.state, numbers(&view_now.ports)), (ProjectState::Starting, vec![9229]));

    let worker = project("Worker", "node --inspect worker.js", None);
    for (seconds, state) in [(2, ProjectState::Starting), (3, ProjectState::Awake)] {
        let linux = running(&worker, seconds);
        linux.listen(5000, 9229);
        assert_eq!(view(&linux, &worker).state, state);
    }

    let debugger = project("Debugger", "node --inspect server.js", 9229);
    let linux = running(&debugger, 1);
    linux.listen(5000, 9229);
    assert_eq!(view(&linux, &debugger).state, ProjectState::Awake, "it is the saved port");
}

#[test]
fn a_project_without_a_port_is_awake_after_three_seconds() {
    let worker = project("Worker", "npm run jobs", None);
    assert_eq!(view(&running(&worker, 2), &worker).state, ProjectState::Starting);
    assert_eq!(view(&running(&worker, 3), &worker).state, ProjectState::Awake);
}

#[test]
fn a_sleeping_project_keeps_its_ports() {
    let ledgerly = project("Ledgerly", "npm run dev", 3000);
    let linux = running(&ledgerly, 60);
    linux.listen(5000, 2999).listen(5000, 3000);
    linux.state().units[0].frozen = true;
    let view = view(&linux, &ledgerly);
    assert_eq!((view.state, numbers(&view.ports)), (ProjectState::Asleep, vec![3000, 2999]));
}

#[test]
fn containers_are_awake_when_their_port_is_open_whoever_holds_it() {
    let database = project("Database", "docker compose up", 5432);
    let linux = running(&database, 60);
    assert_eq!(view(&linux, &database).state, ProjectState::Starting);
    linux.listen_as_service(
        5432,
        0,
        "/user.slice/user-1000.slice/user@1000.service/app.slice/docker.service",
    );
    let view = view(&linux, &database);
    assert_eq!((view.state, numbers(&view.ports)), (ProjectState::Awake, vec![5432]));
}

#[test]
fn a_script_that_starts_containers_is_awake_when_docker_opens_its_port() {
    let shop = project("Shop", "npm run dev", 8080);
    for (holder, state, ports) in [
        ("/system.slice/docker.service", ProjectState::Awake, vec![8080]),
        ("/system.slice/postgresql.service", ProjectState::Starting, vec![]),
    ] {
        let linux = running(&shop, 60);
        linux.listen_as_service(8080, 0, holder);
        let view = view(&linux, &shop);
        assert_eq!((view.state, numbers(&view.ports)), (state, ports), "{holder}");
    }
    let linux = running(&shop, 60);
    linux.listen_as_service(8080, 0, "/system.slice/docker.service").listen(5000, 8081);
    assert_eq!(numbers(&view(&linux, &shop).ports), [8081], "its own server took the next port");
}

#[test]
fn a_server_beside_containers_counts_like_any_other() {
    let shop = project("Shop", "docker compose up -d && npm run dev", 3000);
    let linux = running(&shop, 60);
    linux.listen(5000, 3001);
    let view_now = view(&linux, &shop);
    assert_eq!((view_now.state, numbers(&view_now.ports)), (ProjectState::Awake, vec![3001]));

    linux.listen_as_service(3000, 0, "/system.slice/grafana-server.service");
    assert_eq!(numbers(&view(&linux, &shop).ports), [3001], "somebody else has the saved port");

    let linux = running(&shop, 60);
    linux.listen(5000, 4000).listen_as_service(3000, 0, "/system.slice/docker.service");
    assert_eq!(numbers(&view(&linux, &shop).ports), [3000, 4000], "one of its containers has it");
}

#[test]
fn a_project_that_does_not_run_says_why_and_who_has_its_port() {
    let ledgerly = project("Ledgerly", "npm run dev", 3000);
    let missing = project("Missing", "npm start", None);
    let linux = FakeLinux::new();
    assert_eq!(view(&linux, &ledgerly).state, ProjectState::Off);
    let exit = |project: &Project| Exit { project: project.id.clone(), reason: ExitReason::Code(1) };
    linux.state().failures.extend([exit(&ledgerly), exit(&missing)]);
    linux.listen_as_service(3000, 0, "/system.slice/docker.service");
    let failed = view(&linux, &ledgerly);
    assert_eq!((failed.state, failed.since), (ProjectState::Failed(ExitReason::Code(1)), None));
    assert_eq!(failed.port_taken_by.unwrap().name, "Docker");
    assert_eq!(view(&linux, &missing).state, ProjectState::FolderMissing);
}

#[test]
fn a_project_of_kennel_is_never_elsewhere_or_failed() {
    let ledgerly = project("Ledgerly", "npm run dev", 3000);
    let linux = laptops::run_by_kennel();
    linux.state().failures.push(Exit { project: ledgerly.id.clone(), reason: ExitReason::OutOfMemory });
    let overview = look(&linux, std::slice::from_ref(&ledgerly));
    assert_eq!((&overview.projects[0].state, &overview.strays[0].saved_as), (&ProjectState::Awake, &None));
    assert_eq!(overview.projects[0].port_taken_by, None);
}

#[test]
fn a_project_that_was_removed_while_it_runs_keeps_its_port_and_its_memory() {
    let overview = look(&laptops::run_by_kennel(), &[]);
    assert_eq!((overview.projects, overview.ports[0].holder.name.as_str()), (vec![], "ledgerly"));
    assert!(matches!(overview.ports[0].holder.kind, HolderKind::Project(_)));
}
