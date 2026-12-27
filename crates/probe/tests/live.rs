//! Looks at this machine through the public interface, with real sockets and processes.

#![allow(clippy::unwrap_used, reason = "a test stops at the first surprise")]

use std::{
    net::{TcpListener, TcpStream},
    os::fd::OwnedFd,
    process::{Child, Command, Stdio},
    sync::{Mutex, MutexGuard, PoisonError},
    time::{Duration, SystemTime},
};

use kennel_core::{Agent, Listener, Port, ProcessKey, traits::Probe};
use kennel_probe::{KernelProbe, current_uid};

/// Tests take turns. A child that another test is just starting shares all open sockets for a moment, and
/// would show up as their holder.
fn turn() -> MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    TURN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A child that ends with the test.
struct Helper(Child);

impl Helper {
    fn start(command: &mut Command) -> Self {
        Self(command.spawn().unwrap())
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn look() -> KernelProbe {
    let mut probe = KernelProbe::new().unwrap();
    probe.refresh().unwrap();
    probe
}

fn port_of(listener: &TcpListener) -> Port {
    listener.local_addr().unwrap().port().try_into().unwrap()
}

fn find(probe: &KernelProbe, port: Port) -> Vec<Listener> {
    probe.snapshot().listeners.iter().filter(|listener| listener.port == port).cloned().collect()
}

fn key(probe: &KernelProbe, pid: u32) -> ProcessKey {
    probe.snapshot().process(pid).unwrap().key
}

#[test]
fn sees_this_process() {
    let _turn = turn();
    let probe = look();
    let processes = &probe.snapshot().processes;
    assert!(processes.is_sorted_by_key(|process| process.key.pid));
    let me = probe.snapshot().process(std::process::id()).unwrap();
    assert_eq!(me.uid, current_uid());
    assert!(me.resident > 1 << 20 && me.shared < me.resident, "{me:?}");
    let age = SystemTime::now().duration_since(me.started_at).unwrap();
    assert!(age < Duration::from_secs(60), "{age:?}");
    assert!(processes.iter().any(|process| process.key.pid == me.parent));
}

#[test]
fn sees_the_laptop_as_a_whole() {
    let _turn = turn();
    let probe = look();
    let machine = &probe.snapshot().machine;
    assert!(machine.cores > 0 && machine.cpu == 0.0);
    assert!(machine.memory.used > 0 && machine.memory.used < machine.memory.total, "{machine:?}");
    assert!(machine.disk.used > 0 && machine.disk.used < machine.disk.total, "{machine:?}");
    assert!(machine.swap.used <= machine.swap.total);
}

#[test]
fn processor_use_is_measured_between_two_looks() {
    let _turn = turn();
    let busy = Helper::start(Command::new("sh").args(["-c", "while :; do :; done"]));
    let mut probe = look();
    assert_eq!(probe.snapshot().process(busy.0.id()).unwrap().cpu, 0.0);
    std::thread::sleep(Duration::from_millis(500));
    probe.refresh().unwrap();
    let cpu = probe.snapshot().process(busy.0.id()).unwrap().cpu;
    assert!((20.0..=130.0).contains(&cpu), "{cpu}");
    drop(busy);
    probe.refresh().unwrap();
}

#[test]
fn processes_that_come_and_go_are_no_error() {
    let _turn = turn();
    let _busy: Vec<_> = (0..3)
        .map(|_| Helper::start(Command::new("sh").args(["-c", "while :; do /bin/true; done"])))
        .collect();
    let mut probe = look();
    for _ in 0..50 {
        probe.refresh().unwrap();
        for process in &probe.snapshot().processes {
            assert!(!process.name.contains(char::is_control) && process.cpu >= 0.0, "{process:?}");
            let _ = probe.details(process.key);
        }
    }
}

#[test]
fn finds_a_listener_and_its_holder() {
    let _turn = turn();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let probe = look();
    let [found] = &find(&probe, port_of(&listener))[..] else { panic!("not one listener") };
    assert_eq!(found.address, listener.local_addr().unwrap().ip());
    assert_eq!((found.uid, found.waiting), (current_uid(), 0));
    assert_eq!(found.holders, [key(&probe, std::process::id())]);
    assert!(found.cgroup_id != 0 && found.cgroup.is_some(), "{found:?}");
}

#[test]
fn finds_a_listener_on_ipv6() {
    let _turn = turn();
    let Ok(listener) = TcpListener::bind("[::1]:0") else {
        println!("skipped: this machine has no IPv6");
        return;
    };
    let probe = look();
    let [found] = &find(&probe, port_of(&listener))[..] else { panic!("not one listener") };
    assert_eq!(found.address, listener.local_addr().unwrap().ip());
    assert_eq!(found.holders, [key(&probe, std::process::id())]);
    let _visitor = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    assert_eq!(probe.visitors(&[port_of(&listener)]).unwrap()[&port_of(&listener)], 1);
}

#[test]
fn a_shared_listener_has_two_holders() {
    let _turn = turn();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let shared = OwnedFd::from(listener.try_clone().unwrap());
    let child = Helper::start(Command::new("sleep").arg("60").stdin(Stdio::from(shared)));
    let mut probe = look();
    let both = [key(&probe, std::process::id()), key(&probe, child.0.id())];
    assert_eq!(find(&probe, port_of(&listener))[0].holders, both, "the oldest comes first");
    drop(child);
    probe.refresh().unwrap();
    assert_eq!(find(&probe, port_of(&listener))[0].holders, both[..1]);
}

#[test]
fn counts_visitors_but_not_their_own_end() {
    let _turn = turn();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let quiet = TcpListener::bind("127.0.0.1:0").unwrap();
    let ports = [port_of(&listener), port_of(&quiet)];
    let probe = look();
    let count = || probe.visitors(&ports).unwrap().into_values().collect::<Vec<_>>();
    let mut visitors = Vec::new();
    for expected in 0..=2 {
        let seen = probe.visitors(&ports).unwrap();
        assert_eq!((seen[&ports[0]], seen[&ports[1]]), (expected, 0));
        visitors.push(TcpStream::connect(listener.local_addr().unwrap()).unwrap());
    }
    let answered: Vec<_> = visitors.iter().map(|_| listener.accept().unwrap()).collect();
    assert_eq!(count().iter().sum::<u32>(), 3);
    drop((visitors, answered));
    assert_eq!(count(), [0, 0]);
    assert!(probe.visitors(&[]).unwrap().is_empty());
}

#[test]
fn details_hold_the_mark_of_an_ai_tool_and_nothing_else_of_the_environment() {
    let _turn = turn();
    let folder = tempfile::TempDir::new().unwrap();
    let child = Helper::start(
        Command::new("sleep")
            .arg("60")
            .current_dir(folder.path())
            .env_clear()
            .env("DATABASE_PASSWORD", "hunter2-secret")
            .env("CURSOR_AGENT", "session-secret"),
    );
    let mut probe = look();
    let key = key(&probe, child.0.id());
    let details = probe.details(key).unwrap();
    assert_eq!(details.args, ["sleep", "60"]);
    assert!(details.exe.as_ref().unwrap().is_absolute(), "{details:?}");
    assert_eq!(details.cwd.as_deref(), Some(folder.path().canonicalize().unwrap().as_path()));
    assert_eq!(details.agent, Some(Agent::Cursor));
    let printed = format!("{details:?} {:?}", probe.snapshot().process(key.pid));
    for hidden in ["DATABASE", "hunter2", "CURSOR_AGENT", "session-secret"] {
        assert!(!printed.contains(hidden), "{printed}");
    }

    drop(child);
    assert_eq!(probe.details(key), None);
    probe.refresh().unwrap();
    assert_eq!(probe.details(key), None);
}
