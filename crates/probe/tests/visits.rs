//! Visits a server that does not answer, as a sleeping one.

#![allow(clippy::unwrap_used, reason = "a test stops at the first surprise")]

use std::{
    fs,
    io::Write,
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    process,
    thread::sleep,
    time::Duration,
};

use kennel_core::{
    ProjectId,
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
        group.move_to(&group.folder).then_some(group)
    }

    fn move_to(&self, folder: &Path) -> bool {
        fs::write(folder.join("cgroup.procs"), process::id().to_string()).is_ok()
    }
}

impl Drop for OwnGroup {
    fn drop(&mut self) {
        self.move_to(&self.before);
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
    let mut sensor = KernelVisitSensor::new().unwrap();
    assert_eq!(sensor.visited().unwrap(), []);

    new_visitors(&mut sensor, &project, id, &web);
    open_connections(&mut sensor, &project, id, &web);
    if group.is_some() {
        own_connections(&mut sensor, &project, id, &database);
    }
    if let Ok(both) = TcpListener::bind("[::]:0") {
        let port = both.local_addr().unwrap().port();
        let mut visitor = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let _answered = both.accept().unwrap();
        sensor.attend(&project, id).unwrap();
        visitor.write_all(&[b'x'; 300]).unwrap();
        assert_eq!(sensor.visited().unwrap(), [project.clone()], "IPv4 visitor of an IPv6 server");
    } else {
        println!("skipped: this machine has no IPv6");
    }
}

fn new_visitors(sensor: &mut KernelVisitSensor, project: &ProjectId, id: u64, web: &TcpListener) {
    sensor.attend(project, id).unwrap();
    assert_eq!(sensor.visited().unwrap(), []);
    let visitor = visit(web);
    assert_eq!(sensor.visited().unwrap(), [project.clone()]);
    assert_eq!(sensor.visited().unwrap(), [project.clone()], "still waiting");
    let _answered = web.accept().unwrap();
    assert_eq!(sensor.visited().unwrap(), []);

    let second = visit(web);
    sensor.release(project);
    assert_eq!(sensor.visited().unwrap(), [], "nobody asked for it any more");
    drop((visitor, second, web.accept().unwrap()));
}

fn open_connections(sensor: &mut KernelVisitSensor, project: &ProjectId, id: u64, web: &TcpListener) {
    let mut page = visit(web);
    let answered = web.accept().unwrap();
    let other = visit(web);
    let other_answered = web.accept().unwrap();
    page.write_all(&[b'x'; 500]).unwrap();
    sensor.attend(project, id).unwrap();
    assert_eq!(sensor.visited().unwrap(), [], "what was unread before it slept is not new");
    for _ in 0..10 {
        page.write_all(&[b'x'; 20]).unwrap();
        assert_eq!(sensor.visited().unwrap(), [], "a live-reload ping");
    }
    drop((other, other_answered));
    page.write_all(&[b'x'; 300]).unwrap();
    assert_eq!(sensor.visited().unwrap(), [project.clone()], "a request");
    assert_eq!(sensor.visited().unwrap(), [], "each request counts once");
    drop((page, answered));
    sleep(Duration::from_millis(20));
    assert_eq!(sensor.visited().unwrap(), []);
}

/// A database that answers late is no visitor.
fn own_connections(sensor: &mut KernelVisitSensor, project: &ProjectId, id: u64, database: &TcpListener) {
    let _question = visit(database);
    let mut answer = database.accept().unwrap().0;
    sensor.attend(project, id).unwrap();
    answer.write_all(&[b'x'; 5000]).unwrap();
    assert_eq!(sensor.visited().unwrap(), []);
}
