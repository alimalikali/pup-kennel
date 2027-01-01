//! A pretend Linux for tests, and the sample laptop from the design drawing.

use std::{
    collections::{BTreeMap, HashMap},
    fmt,
    net::{IpAddr, Ipv4Addr},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, SystemTime},
};

use crate::{
    Agent, AppGroup, Battery, BatteryState, Exit, GroupKind, Headline, Holder, HolderKind, Listener, Machine,
    Mood, Origin, Overview, Port, PortRow, Pressure, Process, ProcessDetails, ProcessKey, Project, ProjectId,
    ProjectState, ProjectView, Reach, Snapshot, Stray, Throughput, Topic, Unit, Usage,
    traits::{
        Clock, Folders, Probe, ProbeError, Stop, Supervisor, SupervisorError, TerminateError, Terminator,
        VisitSensor,
    },
};

/// The user in every sample.
pub const UID: u32 = 1000;
/// The home folder in every sample.
pub const HOME: &str = "/home/ali";

/// A port from a number that is known to be good.
///
/// # Panics
/// When the number is 0.
pub fn port(number: u16) -> Port {
    Port::try_from(number).expect("a test port is never 0")
}

/// The moment every sample was taken.
pub fn sample_time() -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000)
}

/// A saved project whose folder is `/home/ali/Dev/<id>`.
pub fn project(name: &str, command: &str, number: impl Into<Option<u16>>) -> Project {
    let id = ProjectId::from_name(name);
    Project {
        dir: PathBuf::from(HOME).join("Dev").join(id.as_str()),
        id,
        name: name.to_owned(),
        command: command.to_owned(),
        port: number.into().map(port),
        auto_sleep_minutes: None,
    }
}

/// A pretend Linux: processes, ports and systemd in one place. Clones share the same state.
///
/// It implements [`Supervisor`] and [`Terminator`], and hands out [`FakeProbe`]s and [`FakeSensor`]s,
/// so what one part does is what the others see.
#[derive(Clone, Debug)]
pub struct FakeLinux {
    state: Arc<Mutex<State>>,
}

/// What [`FakeLinux`] knows. Tests may change it directly.
#[derive(Debug)]
pub struct State {
    /// Processes, ports and laptop numbers.
    pub snapshot: Snapshot,
    /// Command lines and folders.
    pub details: HashMap<ProcessKey, ProcessDetails>,
    /// Visitors per port, from outside the project that listens there.
    pub visitors: BTreeMap<Port, u32>,
    /// Connections per port that come from the same cgroup as the port.
    pub from_inside: BTreeMap<Port, u32>,
    /// Projects somebody tries to reach.
    pub knocking: Vec<ProjectId>,
    /// Projects that the sensor looks after now.
    pub attended: Vec<ProjectId>,
    /// Projects that run.
    pub units: Vec<Unit>,
    /// Projects whose last run ended badly.
    pub failures: Vec<Exit>,
    /// What projects printed.
    pub logs: HashMap<ProjectId, Vec<String>>,
    /// The folder where [`Supervisor::log_path`] says that the files with it are. Nothing writes there.
    pub logs_in: PathBuf,
    /// Every change that was asked for, in order, such as `start ledgerly`.
    pub calls: Vec<String>,
    /// Projects that start without ever listening on their port.
    pub silent: bool,
    /// Projects that ignore a gentle stop. It lasts until somebody forces them.
    pub stubborn: Vec<ProjectId>,
    /// Processes that survive being asked and forced to end.
    pub immortal: Vec<u32>,
    /// Processes that something starts again at once, with a new number and the same ports.
    pub respawning: Vec<u32>,
    /// Whether the watcher can start.
    pub watcher_works: bool,
    /// How many times each of these fails from now on: `units`, `visited`, `attend`, `visitors`,
    /// `refresh`, `failures`, or a change as in [`State::calls`], such as `wake ledgerly`.
    pub failing: HashMap<String, u32>,
    /// How often each question was asked, by the same names as in [`State::failing`].
    pub asked: HashMap<String, u32>,
    next: u32,
}

impl State {
    /// Count a question or a change, and say whether it fails this time.
    fn fails(&mut self, what: &str) -> bool {
        *self.asked.entry(what.to_owned()).or_default() += 1;
        match self.failing.get_mut(what) {
            Some(times) if *times > 0 => {
                *times -= 1;
                true
            }
            _ => false,
        }
    }

    /// Answer a question for the kernel.
    fn ask_kernel(&mut self, what: &'static str) -> Result<(), ProbeError> {
        if self.fails(what) {
            return Err(ProbeError { what, source: std::io::ErrorKind::Interrupted.into() });
        }
        Ok(())
    }

    /// The answer of a systemd that does not answer.
    fn silence() -> SupervisorError {
        SupervisorError::Unavailable("the test said so".into())
    }

    /// Take note of a change that systemd is asked for.
    fn ask_systemd(&mut self, action: &'static str, project: &ProjectId) -> Result<(), SupervisorError> {
        self.ask_systemd_to(action, project, "")
    }

    /// The same, with something more to say about how.
    fn ask_systemd_to(
        &mut self,
        action: &'static str,
        project: &ProjectId,
        how: &str,
    ) -> Result<(), SupervisorError> {
        let call = format!("{action} {project}{how}");
        self.calls.push(call.clone());
        if self.fails(&call) {
            let message = "the test said so".to_owned();
            return Err(SupervisorError::Refused { action, project: project.clone(), message });
        }
        Ok(())
    }
}

impl Default for FakeLinux {
    fn default() -> Self {
        let machine = Machine {
            cores: 8,
            memory: Usage { used: 6 << 30, total: 16 << 30 },
            disk: Usage { used: 200 << 30, total: 500 << 30 },
            ..Machine::default()
        };
        let snapshot =
            Snapshot { taken_at: sample_time(), machine, processes: Vec::new(), listeners: Vec::new() };
        let state = State {
            snapshot,
            details: HashMap::new(),
            visitors: BTreeMap::new(),
            from_inside: BTreeMap::new(),
            knocking: Vec::new(),
            attended: Vec::new(),
            units: Vec::new(),
            failures: Vec::new(),
            logs: HashMap::new(),
            logs_in: PathBuf::from(HOME).join(".local/state/pup-kennel/logs"),
            calls: Vec::new(),
            silent: false,
            stubborn: Vec::new(),
            immortal: Vec::new(),
            respawning: Vec::new(),
            watcher_works: true,
            failing: HashMap::new(),
            asked: HashMap::new(),
            next: 5000,
        };
        let linux = Self { state: Arc::new(Mutex::new(state)) };
        linux.process(1, 0, "systemd").uid(0);
        linux.process(900, 1, "systemd").args(&["/usr/lib/systemd/systemd", "--user"]);
        linux
    }
}

impl FakeLinux {
    /// A laptop that runs only `systemd` (pid 1) and the user's `systemd --user` (pid 900).
    pub fn new() -> Self {
        Self::default()
    }

    /// Look at the state, or change it.
    pub fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Every change that was asked for, in order.
    pub fn calls(&self) -> Vec<String> {
        self.state().calls.clone()
    }

    /// Add a process of the sample user that started an hour ago in a terminal-less session.
    pub fn process(&self, pid: u32, parent: u32, name: &str) -> ProcessBuilder<'_> {
        let mut state = self.state();
        let process = Process {
            key: ProcessKey { pid, start_ticks: u64::from(pid) * 100 },
            parent,
            group: pid,
            session: pid,
            has_terminal: false,
            uid: UID,
            name: name.into(),
            started_at: sample_time() - Duration::from_secs(3600),
            cpu: 0.0,
            resident: 50 << 20,
            shared: 10 << 20,
        };
        state
            .details
            .insert(process.key, ProcessDetails { args: vec![name.to_owned()], ..Default::default() });
        let place = state.snapshot.processes.partition_point(|other| other.key.pid < pid);
        state.snapshot.processes.insert(place, process);
        ProcessBuilder { linux: self, pid }
    }

    /// Let a process listen on a port of this laptop only.
    ///
    /// # Panics
    /// When there is no such process.
    pub fn listen(&self, pid: u32, number: u16) -> &Self {
        let mut state = self.state();
        let holder = state.snapshot.process(pid).expect("the process was added first").clone();
        let cgroup_id =
            state.units.iter().find(|unit| unit.pids.contains(&pid)).map_or(1, |unit| unit.cgroup_id);
        let inode = 100_000 + u32::from(number);
        state.snapshot.listeners.push(Listener {
            port: port(number),
            address: IpAddr::V4(Ipv4Addr::LOCALHOST),
            uid: holder.uid,
            inode,
            cgroup_id,
            cgroup: None,
            waiting: 0,
            holders: if holder.uid == UID { vec![holder.key] } else { Vec::new() },
        });
        drop(state);
        self
    }

    /// Let a service of another user listen on every network, as the kernel shows it: without holders.
    pub fn listen_as_service(&self, number: u16, uid: u32, cgroup: &str) -> &Self {
        self.state().snapshot.listeners.push(Listener {
            port: port(number),
            address: IpAddr::V4(Ipv4Addr::UNSPECIFIED),
            uid,
            inode: 100_000 + u32::from(number),
            cgroup_id: 2,
            cgroup: Some(cgroup.into()),
            waiting: 0,
            holders: Vec::new(),
        });
        self
    }

    /// A probe that sees this laptop.
    pub fn probe(&self) -> FakeProbe {
        let snapshot = self.state().snapshot.clone();
        FakeProbe {
            linux: self.clone(),
            snapshot: Snapshot { processes: Vec::new(), listeners: Vec::new(), ..snapshot },
        }
    }

    /// A sensor that reports the projects in [`State::knocking`] while they are attended.
    pub fn sensor(&self) -> FakeSensor {
        FakeSensor { linux: self.clone() }
    }

    fn end(state: &mut State, pids: &[u32]) {
        for &pid in pids {
            if state.respawning.contains(&pid) {
                Self::respawn(state, pid);
            }
        }
        state.snapshot.processes.retain(|process| !pids.contains(&process.key.pid));
        state.snapshot.listeners.retain(|listener| {
            listener.holders.is_empty() || listener.holders.iter().any(|holder| !pids.contains(&holder.pid))
        });
    }

    fn respawn(state: &mut State, pid: u32) {
        let Some(mut process) = state.snapshot.process(pid).cloned() else { return };
        state.next += 1;
        let (old, new) =
            (process.key, ProcessKey { pid: state.next, start_ticks: u64::from(state.next) * 100 });
        process.key = new;
        let place = state.snapshot.processes.partition_point(|other| other.key.pid < new.pid);
        state.snapshot.processes.insert(place, process);
        let details = state.details.get(&old).cloned().unwrap_or_default();
        state.details.insert(new, details);
        let holders = state.snapshot.listeners.iter_mut().flat_map(|listener| &mut listener.holders);
        holders.filter(|holder| **holder == old).for_each(|holder| *holder = new);
        state.respawning.push(new.pid);
    }

    fn running<'a>(state: &'a mut State, project: &ProjectId) -> Result<&'a mut Unit, SupervisorError> {
        state
            .units
            .iter_mut()
            .find(|unit| unit.project == *project)
            .ok_or_else(|| SupervisorError::NotRunning(project.clone()))
    }
}

/// Fills in a process that was just added with [`FakeLinux::process`].
#[derive(Debug)]
pub struct ProcessBuilder<'a> {
    linux: &'a FakeLinux,
    pid: u32,
}

impl ProcessBuilder<'_> {
    fn change(self, change: impl FnOnce(&mut Process, &mut ProcessDetails)) -> Self {
        let mut state = self.linux.state();
        let State { snapshot, details, .. } = &mut *state;
        let process = snapshot.processes.iter_mut().find(|process| process.key.pid == self.pid);
        if let Some(process) = process {
            change(process, details.entry(process.key).or_default());
        }
        drop(state);
        self
    }

    /// The command line.
    pub fn args(self, args: &[&str]) -> Self {
        self.change(|_, details| details.args = args.iter().map(|&arg| arg.to_owned()).collect())
    }

    /// The program file.
    pub fn exe(self, path: &str) -> Self {
        self.change(|_, details| details.exe = Some(path.into()))
    }

    /// The working folder.
    pub fn cwd(self, path: &str) -> Self {
        self.change(|_, details| details.cwd = Some(path.into()))
    }

    /// The AI tool that left its mark.
    pub fn agent(self, agent: Agent) -> Self {
        self.change(|_, details| details.agent = Some(agent))
    }

    /// The owner.
    pub fn uid(self, uid: u32) -> Self {
        self.change(|process, _| process.uid = uid)
    }

    /// A terminal, shared with every process in the same session.
    pub fn terminal(self, session: u32) -> Self {
        self.change(|process, _| {
            process.has_terminal = true;
            process.session = session;
        })
    }

    /// The process group.
    pub fn group(self, group: u32) -> Self {
        self.change(|process, _| process.group = group)
    }

    /// Memory and the part of it that is shared, in MB, and processor use in percent of one core.
    pub fn uses(self, resident_mb: u64, shared_mb: u64, cpu: f32) -> Self {
        self.change(|process, _| {
            process.resident = resident_mb << 20;
            process.shared = shared_mb << 20;
            process.cpu = cpu;
        })
    }

    /// How long ago it started.
    pub fn age(self, age: Duration) -> Self {
        self.change(|process, _| process.started_at = sample_time() - age)
    }
}

/// Sees what [`FakeLinux`] has, as of its last refresh.
#[derive(Debug)]
pub struct FakeProbe {
    linux: FakeLinux,
    snapshot: Snapshot,
}

impl Probe for FakeProbe {
    fn refresh(&mut self) -> Result<(), ProbeError> {
        let mut state = self.linux.state();
        state.ask_kernel("refresh")?;
        self.snapshot = state.snapshot.clone();
        Ok(())
    }

    fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }

    fn details(&self, process: ProcessKey) -> Option<Arc<ProcessDetails>> {
        self.linux.state().details.get(&process).cloned().map(Arc::new)
    }

    fn visitors(&self, ports: &[Port]) -> Result<BTreeMap<Port, u32>, ProbeError> {
        self.visitors_from_outside(ports, &[])
    }

    fn visitors_from_outside(
        &self,
        ports: &[Port],
        cgroup_ids: &[u64],
    ) -> Result<BTreeMap<Port, u32>, ProbeError> {
        let mut state = self.linux.state();
        state.ask_kernel("visitors")?;
        let count = |port: &Port| {
            let mut listeners = state.snapshot.listeners.iter().filter(|listener| listener.port == *port);
            let is_left_out = listeners.any(|listener| cgroup_ids.contains(&listener.cgroup_id));
            let from_inside = state.from_inside.get(port).filter(|_| !is_left_out);
            state.visitors.get(port).copied().unwrap_or(0) + from_inside.copied().unwrap_or(0)
        };
        Ok(ports.iter().map(|port| (*port, count(port))).collect())
    }
}

/// Reports the projects in [`State::knocking`] that it attends.
#[derive(Debug)]
pub struct FakeSensor {
    linux: FakeLinux,
}

impl VisitSensor for FakeSensor {
    fn attend(&mut self, project: &ProjectId, _cgroup_id: u64) -> Result<(), ProbeError> {
        self.linux.state().ask_kernel("attend")?;
        self.release(project);
        self.linux.state().attended.push(project.clone());
        Ok(())
    }

    fn release(&mut self, project: &ProjectId) {
        self.linux.state().attended.retain(|other| other != project);
    }

    fn visited(&mut self) -> Result<Vec<ProjectId>, ProbeError> {
        let mut state = self.linux.state();
        state.ask_kernel("visited")?;
        Ok(state.attended.iter().filter(|project| state.knocking.contains(project)).cloned().collect())
    }
}

impl Supervisor for FakeLinux {
    fn start(&self, project: &Project) -> Result<(), SupervisorError> {
        let mut state = self.state();
        state.ask_systemd("start", &project.id)?;
        if state.units.iter().any(|unit| unit.project == project.id) {
            return Err(SupervisorError::AlreadyRunning(project.id.clone()));
        }
        state.failures.retain(|exit| exit.project != project.id);
        state.next += 1;
        let pid = state.next;
        state.units.push(Unit {
            project: project.id.clone(),
            cgroup_id: u64::from(pid) + 1_000_000,
            frozen: false,
            pids: vec![pid],
            memory: 100 << 20,
            swapped: 0,
            cpu_usec: 0,
        });
        let silent = state.silent;
        drop(state);
        self.process(pid, 900, "node").cwd(&project.dir.to_string_lossy()).age(Duration::ZERO);
        if let Some(port) = project.port.filter(|_| !silent) {
            self.listen(pid, port.get());
        }
        Ok(())
    }

    fn stop(&self, project: &ProjectId, how: Stop) -> Result<(), SupervisorError> {
        let mut state = self.state();
        state.ask_systemd_to("stop", project, if how == Stop::Now { " now" } else { "" })?;
        let pids = Self::running(&mut state, project)?.pids.clone();
        if how == Stop::Gently && state.stubborn.contains(project) {
            drop(state);
            while self.state().units.iter().any(|unit| unit.project == *project) {
                std::thread::sleep(Duration::from_millis(5));
            }
            return Ok(());
        }
        state.units.retain(|unit| unit.project != *project);
        Self::end(&mut state, &pids);
        Ok(())
    }

    fn sleep(&self, project: &ProjectId) -> Result<(), SupervisorError> {
        let mut state = self.state();
        state.ask_systemd("sleep", project)?;
        let watcher_works = state.watcher_works;
        let unit = Self::running(&mut state, project)?;
        if !watcher_works {
            return Err(SupervisorError::NoWatcher("the test said so".into()));
        }
        unit.frozen = true;
        Ok(())
    }

    fn wake(&self, project: &ProjectId) -> Result<(), SupervisorError> {
        let mut state = self.state();
        state.ask_systemd("wake", project)?;
        Self::running(&mut state, project)?.frozen = false;
        Ok(())
    }

    fn ensure_watcher(&self) -> Result<(), SupervisorError> {
        let mut state = self.state();
        state.calls.push("ensure watcher".to_owned());
        if state.watcher_works { Ok(()) } else { Err(SupervisorError::NoWatcher("the test said so".into())) }
    }

    fn reclaim(&self, project: &ProjectId) -> Result<(), SupervisorError> {
        let mut state = self.state();
        state.ask_systemd("reclaim", project)?;
        let unit = Self::running(&mut state, project)?;
        unit.swapped += unit.memory;
        unit.memory = 0;
        Ok(())
    }

    fn units(&self) -> Result<Vec<Unit>, SupervisorError> {
        let mut state = self.state();
        if state.fails("units") {
            return Err(State::silence());
        }
        Ok(state.units.clone())
    }

    fn failures(&self) -> Result<Vec<Exit>, SupervisorError> {
        let mut state = self.state();
        state.calls.push("failures".to_owned());
        if state.fails("failures") {
            return Err(State::silence());
        }
        Ok(state.failures.clone())
    }

    fn log_tail(&self, project: &ProjectId, lines: usize) -> Result<Vec<String>, SupervisorError> {
        let state = self.state();
        let log = state.logs.get(project).cloned().unwrap_or_default();
        Ok(log[log.len().saturating_sub(lines)..].to_vec())
    }

    fn log_path(&self, project: &ProjectId) -> PathBuf {
        self.state().logs_in.join(format!("{project}.log"))
    }

    fn trim_log(&self, project: &ProjectId) -> Result<(), SupervisorError> {
        self.state().ask_systemd("trim", project)
    }

    fn spare(&self, project: &ProjectId, programs: &[ProcessKey]) -> Result<(), SupervisorError> {
        let mut state = self.state();
        let pids: Vec<u32> = programs.iter().map(|key| key.pid).collect();
        state.ask_systemd_to("spare", project, &format!(" {pids:?}"))?;
        Self::running(&mut state, project)?.pids.retain(|pid| !pids.contains(pid));
        Ok(())
    }

    fn forget(&self, project: &ProjectId) -> Result<(), SupervisorError> {
        let mut state = self.state();
        state.ask_systemd("forget", project)?;
        state.logs.remove(project);
        Ok(())
    }
}

impl Terminator for FakeLinux {
    fn terminate(&self, targets: &[ProcessKey], grace: Duration) -> Result<(), TerminateError> {
        let mut state = self.state();
        let mut pids: Vec<u32> = targets
            .iter()
            .filter(|target| {
                state.snapshot.process(target.pid).is_some_and(|process| process.key == **target)
            })
            .map(|target| target.pid)
            .collect();
        pids.sort_unstable();
        let list: Vec<String> = pids.iter().map(ToString::to_string).collect();
        let how = if grace.is_zero() { " now" } else { "" };
        state.calls.push(format!("terminate {}{how}", list.join(" ")));
        if let Some(&foreign) =
            pids.iter().find(|&&pid| state.snapshot.process(pid).is_some_and(|process| process.uid != UID))
        {
            return Err(TerminateError::NotAllowed(foreign));
        }
        let survivor = pids.iter().copied().find(|pid| state.immortal.contains(pid));
        pids.retain(|pid| Some(*pid) != survivor);
        Self::end(&mut state, &pids);
        survivor.map_or(Ok(()), |pid| Err(TerminateError::Survived(pid)))
    }

    fn ask(&self, targets: &[ProcessKey], _patience: Duration) -> Result<bool, TerminateError> {
        let mut state = self.state();
        let pids: Vec<u32> = targets.iter().map(|target| target.pid).collect();
        let list: Vec<String> = pids.iter().map(ToString::to_string).collect();
        state.calls.push(format!("ask {}", list.join(" ")));
        // An app takes its helpers along when it quits.
        let (stays, ends): (Vec<ProcessKey>, Vec<ProcessKey>) =
            targets.iter().partition(|target| state.immortal.contains(&target.pid));
        let gone: Vec<u32> = ends
            .iter()
            .flat_map(|target| crate::rules::with_descendants(&state.snapshot, *target))
            .map(|process| process.pid)
            .collect();
        Self::end(&mut state, &gone);
        Ok(stays.is_empty())
    }
}

/// Folders that are known in advance: every folder under `/home/ali/Dev/<name>` belongs to the project
/// `<name>`.
#[derive(Clone, Copy, Debug, Default)]
pub struct FakeFolders;

impl Folders for FakeFolders {
    fn root_of(&self, dir: &Path) -> Option<PathBuf> {
        let dev = Path::new(HOME).join("Dev");
        let name = dir.strip_prefix(&dev).ok()?.components().next()?;
        Some(dev.join(name))
    }

    fn name_of(&self, root: &Path) -> String {
        root.file_name().unwrap_or_default().to_string_lossy().into_owned()
    }

    fn exists(&self, dir: &Path) -> bool {
        !dir.ends_with("missing")
    }
}

/// A clock that moves only when somebody waits, so tests with long waits end at once. Clones show the
/// same time.
#[derive(Clone, Default)]
pub struct FakeClock {
    time: Arc<Mutex<Duration>>,
    events: Arc<Mutex<Vec<(Duration, Event)>>>,
}

/// Something that happens while somebody waits.
type Event = Box<dyn FnOnce() + Send>;

impl FakeClock {
    /// Let something happen at this moment, for example a visitor who comes while others wait.
    pub fn at(&self, moment: Duration, event: impl FnOnce() + Send + 'static) -> &Self {
        let mut events = self.events.lock().unwrap_or_else(PoisonError::into_inner);
        let place = events.partition_point(|(other, _)| *other <= moment);
        events.insert(place, (moment, Box::new(event)));
        drop(events);
        self
    }

    /// Take the first event that is due at this moment.
    fn due(&self, now: Duration) -> Option<(Duration, Event)> {
        let mut events = self.events.lock().unwrap_or_else(PoisonError::into_inner);
        events.first().is_some_and(|(moment, _)| *moment <= now).then(|| events.remove(0))
    }

    /// Time never runs backwards, also when several threads wait.
    fn move_to(&self, moment: Duration) {
        let mut time = self.time.lock().unwrap_or_else(PoisonError::into_inner);
        *time = moment.max(*time);
    }
}

impl fmt::Debug for FakeClock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FakeClock").field("time", &self.now()).finish_non_exhaustive()
    }
}

impl Clock for FakeClock {
    fn now(&self) -> Duration {
        *self.time.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn pause(&self, time: Duration) {
        let end = self.now() + time;
        while let Some((moment, event)) = self.due(end) {
            self.move_to(moment);
            event();
        }
        self.move_to(end);
    }
}

#[allow(clippy::too_many_lines)]
/// The laptop from the design drawing: three projects, two dev servers left running, and Chrome.
pub fn demo_overview() -> Overview {
    let now = sample_time();
    let hours = |hours: u64| now - Duration::from_secs(hours * 3600);
    let stray_key = |pid: u32| ProcessKey { pid, start_ticks: u64::from(pid) * 100 };
    let ledgerly = project("Ledgerly", "npm run dev", 3000);
    let portfolio = project("Portfolio", "npm run dev", 5173);
    let payrollx = project("PayrollX server", "npm start", 8080);
    let machine = Machine {
        cores: 8,
        cpu: 18.0,
        memory: Usage { used: 12_026_000_000, total: 16 << 30 },
        swap: Usage { used: 220 << 20, total: 4 << 30 },
        pressure: Pressure { cpu: 1.2, memory: 0.0, io: 0.3 },
        disk: Usage { used: 312 << 30, total: 476 << 30 },
        disk_traffic: Throughput { incoming: 1_200_000, outgoing: 400_000 },
        network: Throughput { incoming: 350_000, outgoing: 42_000 },
        temperature: Some(58.0),
        battery: Some(Battery {
            percent: 64,
            state: BatteryState::Discharging,
            watts: Some(14.2),
            left: Some(Duration::from_secs(130 * 60)),
        }),
    };
    let stray =
        |pid: u32, name: &str, number: u16, command: &str, origin: Origin, since, cpu, memory_mb: u64| {
            Stray {
                key: stray_key(pid),
                name: name.to_owned(),
                dir: PathBuf::from(HOME).join("Dev").join(name),
                command: command.to_owned(),
                ports: vec![port(number)],
                origin,
                since,
                left_running: true,
                cpu,
                memory: memory_mb << 20,
                processes: vec![stray_key(pid), stray_key(pid + 1)],
                saved_as: None,
            }
        };
    let row = |number: u16, reach: Reach, name: &str, kind: HolderKind| PortRow {
        port: port(number),
        reach,
        holder: Holder { name: name.to_owned(), kind },
        label: None,
    };
    let group = |kind: GroupKind, name: &str, memory: u64, cpu: f32, processes: usize| AppGroup {
        kind,
        name: name.to_owned(),
        memory,
        cpu,
        processes,
    };
    let system = |command: &str| HolderKind::System { stop_command: Some(command.to_owned()) };
    Overview {
        taken_at: now,
        headline: Headline {
            mood: Mood::Calm,
            topic: Topic::Memory,
            text: "All calm. Memory is the one to watch: Chrome holds 4.1 of your 16 GB.".to_owned(),
        },
        machine,
        projects: vec![
            ProjectView {
                project: ledgerly.clone(),
                state: ProjectState::Awake,
                ports: vec![port(3000)],
                since: Some(hours(2)),
                cpu: 2.0,
                memory: 470 << 20,
                swapped: 0,
                port_taken_by: None,
            },
            ProjectView {
                project: portfolio.clone(),
                state: ProjectState::Asleep,
                ports: vec![port(5173)],
                since: Some(hours(26)),
                cpu: 0.0,
                memory: 3 << 20,
                swapped: 310 << 20,
                port_taken_by: None,
            },
            ProjectView {
                project: payrollx,
                state: ProjectState::Off,
                ports: Vec::new(),
                since: None,
                cpu: 0.0,
                memory: 0,
                swapped: 0,
                port_taken_by: None,
            },
        ],
        strays: vec![
            stray(
                7100,
                "debate-lab",
                3001,
                "npm run dev",
                Origin::Agent(Agent::ClaudeCode),
                hours(3),
                4.0,
                612,
            ),
            stray(7200, "IntentLedger", 4000, "npm start", Origin::Unknown, hours(27), 0.0, 148),
        ],
        ports: vec![
            row(631, Reach::ThisLaptop, "Printing", system("sudo systemctl stop cups")),
            row(3000, Reach::Network, "Ledgerly", HolderKind::Project(ledgerly.id.clone())),
            row(3001, Reach::Network, "debate-lab", HolderKind::Stray(stray_key(7100))),
            row(4000, Reach::ThisLaptop, "IntentLedger", HolderKind::Stray(stray_key(7200))),
            row(5173, Reach::ThisLaptop, "Portfolio", HolderKind::Project(portfolio.id.clone())),
            row(5432, Reach::ThisLaptop, "PostgreSQL", system("sudo systemctl stop postgresql")),
        ],
        groups: vec![
            group(GroupKind::App, "Chrome", 4_402_000_000, 21.0, 34),
            group(GroupKind::System, "Linux and the rest", 2_792_000_000, 6.0, 187),
            group(GroupKind::App, "VS Code", 2_040_000_000, 9.0, 21),
            group(GroupKind::App, "Slack", 1_503_000_000, 1.0, 9),
            group(GroupKind::Stray(stray_key(7100)), "debate-lab", 612 << 20, 4.0, 4),
            group(GroupKind::Project(ledgerly.id), "Ledgerly", 470 << 20, 2.0, 5),
            group(GroupKind::Stray(stray_key(7200)), "IntentLedger", 148 << 20, 0.0, 2),
            group(GroupKind::Project(portfolio.id), "Portfolio", 3 << 20, 0.0, 4),
        ],
    }
}
