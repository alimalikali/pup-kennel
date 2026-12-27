//! Visits a server that does not answer, as a sleeping one.

#![allow(clippy::unwrap_used, reason = "a test stops at the first surprise")]

use std::{
    fs,
    io::Write,
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{self, Child, Command},
    thread::sleep,
    time::Duration,
};

use kennel_core::{
    Port, ProjectId,
    traits::{Probe, VisitSensor},
};
use kennel_probe::{KernelProbe, KernelVisitSensor};

/// A cgroup for this test alone, because others on the same machine may have visitors waiting too.
struct OwnGroup {
    before: PathBuf,
    folder: PathBuf,
}

impl OwnGroup {
    /// `None` where that needs more rights.
    fn join() -> Option<Self> {
        let unified = Path::new("/sys/fs/cgroup/unified");
        let root = if unified.exists() { unified } else { Path::new("/sys/fs/cgroup") };
        let groups = fs::read_to_string("/proc/self/cgroup").ok()?;
        let path = groups.lines().find_map(|line| line.strip_prefix("0::/"))?;
        let before = root.join(path);
        let folder = before.join(format!("kennel-probe-test-{}", process::id()));
        fs::create_dir(&folder).ok()?;
        let group = Self { before, folder };
        enter(&group.folder).then_some(group)
    }
}

fn enter(group: &Path) -> bool {
    fs::write(group.join("cgroup.procs"), process::id().to_string()).is_ok()
}

impl Drop for OwnGroup {
    fn drop(&mut self) {
        enter(&self.before);
        let _ = fs::remove_dir(&self.folder);
    }
}

fn server(address: &str) -> TcpListener {
    TcpListener::bind(address).unwrap()
}

fn visit(server: &TcpListener) -> TcpStream {
    TcpStream::connect(server.local_addr().unwrap()).unwrap()
}

fn cgroup_of(server: &TcpListener) -> u64 {
    let mut probe = KernelProbe::new().unwrap();
    probe.refresh().unwrap();
    let port = server.local_addr().unwrap().port();
    probe.snapshot().listeners.iter().find(|listener| listener.port.get() == port).unwrap().cgroup_id
}

/// Whether somebody visits the project `web`. Nobody ever visits another one here.
fn visited(sensor: &mut KernelVisitSensor) -> bool {
    let visited = sensor.visited().unwrap();
    assert!(visited.is_empty() || visited == [ProjectId::from_name("web")], "{visited:?}");
    !visited.is_empty()
}

/// Everything about visits is in one test, because joining a cgroup moves the whole test program.
#[test]
fn notices_visits_and_nothing_else() {
    let database = server("127.0.0.1:0");
    let group = OwnGroup::join();
    let web = server("127.0.0.1:0");
    let id = cgroup_of(&web);
    if let Some(group) = &group {
        assert_ne!(id, cgroup_of(&database), "{:?}", group.folder);
    } else {
        println!("no cgroup of our own, so others may disturb this test");
    }
    let project = ProjectId::from_name("web");
    let sensor = &mut KernelVisitSensor::new().unwrap();
    assert!(!visited(sensor));
    sensor.attend(&ProjectId::from_name("other"), u64::MAX).unwrap();

    new_visitors(sensor, &project, id, &web);
    open_connections(sensor, &project, id, &web);
    if let Some(group) = &group {
        own_connections(sensor, &project, id, &database);
        connections_inside(group, id, &web, cgroup_of(&database));
    }
    if let Ok(both) = TcpListener::bind("[::]:0") {
        let port = both.local_addr().unwrap().port();
        let mut visitor = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let _answered = both.accept().unwrap();
        sensor.attend(&project, id).unwrap();
        visitor.write_all(&[b'x'; 300]).unwrap();
        assert!(visited(sensor), "IPv4 visitor of an IPv6 server");
    } else {
        println!("skipped: this machine has no IPv6");
    }
}

fn new_visitors(sensor: &mut KernelVisitSensor, project: &ProjectId, id: u64, web: &TcpListener) {
    sensor.attend(project, id).unwrap();
    assert!(!visited(sensor));
    let visitor = visit(web);
    assert!(visited(sensor));
    assert!(visited(sensor), "still waiting");
    let _answered = web.accept().unwrap();
    assert!(!visited(sensor));

    let second = visit(web);
    sensor.release(project);
    assert!(!visited(sensor), "nobody asked for it any more");
    drop((visitor, second, web.accept().unwrap()));
}

fn open_connections(sensor: &mut KernelVisitSensor, project: &ProjectId, id: u64, web: &TcpListener) {
    let mut page = visit(web);
    let answered = web.accept().unwrap();
    let other = visit(web);
    let other_answered = web.accept().unwrap();
    page.write_all(&[b'x'; 50]).unwrap();
    sensor.attend(project, id).unwrap();
    assert!(!visited(sensor), "a live-reload ping that came before the sensor looked");
    page.write_all(&[b'x'; 500]).unwrap();
    sensor.attend(project, id).unwrap();
    assert!(visited(sensor), "a request that came before the sensor looked still waits for its answer");
    assert!(!visited(sensor), "each request counts once");
    for _ in 0..10 {
        page.write_all(&[b'x'; 20]).unwrap();
        assert!(!visited(sensor), "a live-reload ping");
    }
    drop((other, other_answered));
    page.write_all(&[b'x'; 300]).unwrap();
    assert!(visited(sensor), "a request");
    assert!(!visited(sensor), "each request counts once");
    drop((page, answered));
    sleep(Duration::from_millis(20));
    assert!(!visited(sensor));
}

/// A database that answers late is no visitor.
fn own_connections(sensor: &mut KernelVisitSensor, project: &ProjectId, id: u64, database: &TcpListener) {
    let _question = visit(database);
    let mut answer = database.accept().unwrap().0;
    sensor.attend(project, id).unwrap();
    answer.write_all(&[b'x'; 5000]).unwrap();
    assert!(!visited(sensor));
}

/// A program that keeps a connection open until it is dropped, and the server's end of it.
struct Program(Child, #[expect(dead_code, reason = "the connection ends with it")] TcpStream);

impl Program {
    fn connected_to(server: &TcpListener) -> Self {
        let port = server.local_addr().unwrap().port();
        let connect = format!("exec 3<>/dev/tcp/127.0.0.1/{port} && exec sleep 60");
        let program = Command::new("bash").args(["-c", &connect]).spawn().unwrap();
        Self(program, server.accept().unwrap().0)
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// What a project says to itself is no visit. Whoever comes from another cgroup is a visitor, also when that
/// is another project.
fn connections_inside(group: &OwnGroup, id: u64, web: &TcpListener, other: u64) {
    let probe = KernelProbe::new().unwrap();
    let port = Port::try_from(web.local_addr().unwrap().port()).unwrap();
    let count = |closed: &[u64]| probe.visitors_from_outside(&[port], closed).unwrap()[&port];
    let own = Program::connected_to(web);
    assert_eq!((count(&[id]), count(&[other]), count(&[])), (0, 1, 1), "a program of the project");
    assert!(enter(&group.before));
    let visitor = Program::connected_to(web);
    assert!(enter(&group.folder));
    assert_eq!((count(&[id]), count(&[id, other]), count(&[])), (1, 1, 2), "a program from outside, too");
    drop(own);
    assert_eq!(count(&[id]), 1);
    drop(visitor);
    assert_eq!(count(&[]), 0);
}
