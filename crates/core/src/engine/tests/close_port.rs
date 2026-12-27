use super::*;
use crate::{
    Holder, HolderKind, ProcessKey,
    engine::{CloseError, Closed},
    testing::port,
    traits::{Clock, Stop, TerminateError},
};

fn close(laptop: &Laptop, number: u16, sure: bool) -> Result<Closed, CloseError> {
    laptop.kennel(&[]).close_port(port(number), sure)
}

/// Discord listens on a port for its games, and Chrome is open beside it.
fn discord(laptop: &Laptop) {
    laptop.linux.process(500, 900, "Discord").exe("/usr/share/discord/Discord").uses(300, 0, 0.0);
    laptop.linux.process(501, 500, "Discord").exe("/usr/share/discord/Discord");
    laptop.linux.process(502, 501, "Discord").exe("/usr/share/discord/Discord");
    laptop.linux.process(600, 900, "chrome").exe("/opt/google/chrome/chrome").uses(300, 0, 0.0);
    laptop.linux.listen(501, 6463);
}

#[test]
fn says_when_a_port_is_free() {
    let problem = close(&Laptop::new(), 3000, true).unwrap_err();
    assert_eq!(problem.to_string(), "Nothing is using port 3000");
}

#[test]
fn stops_the_project_that_holds_it() {
    let laptop = Laptop::new();
    let kennel = laptop.kennel(&[laptop.project("Ledgerly", "npm run dev", 3000)]);
    kennel.start(&id("ledgerly"), super::super::StartOptions::default()).unwrap();
    let pid = unit(&laptop.linux, "ledgerly", |unit| unit.pids[0]);
    laptop.linux.listen(pid, 24678);
    let closed = kennel.close_port(port(3000), false).unwrap();
    let holder = Holder { name: "Ledgerly".to_owned(), kind: HolderKind::Project(id("ledgerly")) };
    assert_eq!(closed, Closed { port: port(3000), holder, also_closed: vec![port(24678)] });
    assert_eq!(laptop.changes(), ["start ledgerly", "stop ledgerly"]);
}

#[test]
fn stops_the_whole_command_that_somebody_typed() {
    let laptop = Laptop::new();
    laptop.dev_server(700, "debate-lab", 3001).dev_server(710, "portfolio", 5173);
    laptop.linux.listen(703, 9229);
    let closed = close(&laptop, 3001, false).unwrap();
    assert_eq!((closed.holder.name.as_str(), closed.also_closed), ("debate-lab", vec![port(9229)]));
    assert_eq!(laptop.changes(), ["terminate 701 702 703 704"]);
    assert!(laptop.lives(700) && laptop.lives(300), "the shell and the terminal stay");
}

#[test]
fn forces_everybody_at_once_when_asked_to() {
    let laptop = Laptop::new();
    laptop.dev_server(700, "debate-lab", 3001);
    let kennel = laptop.kennel(&[laptop.project("Ledgerly", "npm run dev", 3000)]);
    kennel.start(&id("ledgerly"), super::super::StartOptions::default()).unwrap();
    for number in [3000, 3001] {
        kennel.close_port_as(port(number), false, Stop::Now).unwrap();
    }
    assert_eq!(laptop.changes(), ["start ledgerly", "stop ledgerly now", "terminate 701 702 703 704 now"]);
}

#[test]
fn asks_before_it_ends_an_app() {
    let laptop = Laptop::new();
    discord(&laptop);
    let problem = close(&laptop, 6463, false).unwrap_err();
    assert_eq!(problem.to_string(), "Port 6463 is used by Discord, which is not a dev server");
    assert_eq!(laptop.changes(), [""; 0]);
    close(&laptop, 6463, true).unwrap();
    assert_eq!(laptop.changes(), ["terminate 500 501 502"]);
    assert!(laptop.lives(600));
}

#[test]
fn shows_the_command_for_a_program_of_the_system() {
    let laptop = Laptop::new();
    laptop.linux.listen_as_service(
        5432,
        120,
        "/system.slice/system-postgresql.slice/postgresql@16-main.service",
    );
    let problem = close(&laptop, 5432, true).unwrap_err();
    assert_eq!(
        problem.to_string(),
        "Port 5432 is used by PostgreSQL, which belongs to the system. \
         To close it, run: sudo systemctl stop postgresql@16-main"
    );
    assert_eq!(laptop.changes(), [""; 0]);
}

#[test]
fn stops_its_own_part_and_tells_what_is_left() {
    let laptop = Laptop::new();
    laptop.dev_server(700, "debate-lab", 8080);
    laptop.linux.listen_as_service(8080, 0, "/system.slice/nginx.service");
    let problem = close(&laptop, 8080, false).unwrap_err();
    assert!(matches!(problem, CloseError::NeedsRoot { name, .. } if name == "nginx"));
    assert_eq!(laptop.changes(), ["terminate 701 702 703 704"]);
    assert_eq!(laptop.clock.now(), Duration::ZERO, "no reason to wait");
}

#[test]
fn stops_everybody_who_shares_it() {
    let laptop = Laptop::new();
    laptop.dev_server(700, "debate-lab", 3000).dev_server(710, "portfolio", 3000);
    close(&laptop, 3000, false).unwrap();
    assert_eq!(laptop.changes(), ["terminate 701 702 703 704 711 712 713 714"]);
}

#[test]
fn waits_until_the_port_is_free_and_tells_when_it_is_taken_again() {
    let laptop = Laptop::new();
    laptop.dev_server(700, "debate-lab", 3001);
    laptop.linux.state().respawning.push(703);
    let problem = close(&laptop, 3001, false).unwrap_err();
    assert!(matches!(problem, CloseError::TakenAgain { holder, .. } if holder.name == "debate-lab"));
    assert_eq!(laptop.clock.now(), Kennel::PORT_RELEASE);

    let laptop = Laptop::new();
    laptop.dev_server(700, "debate-lab", 3001);
    laptop.linux.state().respawning.push(703);
    laptop.at(300, |linux| linux.state().snapshot.listeners.clear());
    close(&laptop, 3001, false).unwrap();
    assert_eq!(laptop.clock.now(), Duration::from_millis(300));
}

#[test]
fn tells_when_the_holder_does_not_end() {
    let laptop = Laptop::new();
    laptop.dev_server(700, "debate-lab", 3001);
    laptop.linux.state().immortal.push(703);
    let problem = close(&laptop, 3001, false).unwrap_err();
    assert!(matches!(problem, CloseError::Terminate(TerminateError::Survived(703))));
}

#[test]
fn never_ends_itself_or_what_it_runs_in() {
    // Kennel runs in a terminal of VS Code, which holds a port too.
    let laptop = Laptop::new();
    laptop.linux.process(800, 900, "code").exe("/usr/share/code/code").uses(300, 0, 0.0);
    laptop.linux.process(801, 800, "code").exe("/usr/share/code/code");
    laptop.linux.process(802, 800, "bash").terminal(802);
    laptop.linux.process(803, 802, "kennel").terminal(802);
    laptop.linux.listen(801, 40100);
    let kennel = laptop.kennel(&[]).running_as(803);
    let problem = kennel.close_port(port(40100), true).unwrap_err();
    assert!(matches!(problem, CloseError::NotADevServer { holder, .. } if holder.name == "VS Code"));

    // Kennel is called by a script of the dev server itself.
    laptop.dev_server(700, "debate-lab", 3001);
    laptop.linux.process(706, 703, "kennel").cwd(&laptop.folder("debate-lab"));
    let kennel = laptop.kennel(&[]).running_as(706);
    assert!(matches!(kennel.close_port(port(3001), true), Err(CloseError::NotADevServer { .. })));
    assert_eq!(laptop.changes(), [""; 0]);

    // Asked to stop that server, it ends everything around itself.
    kennel.stop_stray(&laptop.stray()).unwrap();
    assert_eq!(laptop.changes(), ["terminate 704"]);
}

#[test]
fn survives_a_process_list_that_makes_no_sense() {
    let laptop = Laptop::new();
    discord(&laptop);
    laptop.linux.process(701, 702, "sh");
    laptop.linux.process(702, 701, "sh");
    laptop.linux.process(703, 702, "kennel");
    let kennel = laptop.kennel(&[]).running_as(703);
    kennel.close_port(port(6463), true).unwrap();
    let key = ProcessKey { pid: 500, start_ticks: 50_000 };
    assert!(!laptop.linux.state().snapshot.processes.iter().any(|process| process.key == key));
}
