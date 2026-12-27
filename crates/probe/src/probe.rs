use std::{
    cell::RefCell,
    collections::{BTreeMap, HashSet},
    env,
    net::SocketAddr,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

use kennel_core::{
    Listener, Machine, Port, ProcessDetails, ProcessKey, Snapshot,
    traits::{Probe, ProbeError},
};

use crate::{
    cgroups::Cgroups,
    current_uid,
    details::Details,
    holders::Holders,
    machine::MachineReader,
    processes::ProcessTable,
    sensors::Sensors,
    sock_diag::{CONNECTED, LISTENING, Socket},
    sockets::Sockets,
};

/// The kernel counts processor time in steps of 10 ms, so a rate over less time than this says little.
const SHORTEST_RATE: Duration = Duration::from_millis(100);

/// How long the first refresh waits for the temperature, so that the first picture can show it.
const FIRST_WAIT: Duration = Duration::from_millis(5);

/// Where the kernel shows its files, and the user's home. Tests put folders of their own in these places.
struct Roots {
    proc: PathBuf,
    sys: PathBuf,
    home: PathBuf,
}

const PROCESSES: &str = "the list of processes";
const MACHINE: &str = "memory and processor use";

/// Sees everything on this laptop that a normal user may see.
pub struct KernelProbe {
    snapshot: Snapshot,
    machine: MachineReader,
    sensors: Sensors,
    processes: ProcessTable,
    sockets: RefCell<Sockets>,
    cgroups: Cgroups,
    holders: Holders,
    details: RefCell<Details>,
    rated_at: Option<Instant>,
}

impl KernelProbe {
    /// Get ready to look. Reads nothing yet.
    pub fn new() -> Result<Self, ProbeError> {
        let home = env::var_os("HOME").unwrap_or_else(|| "/".into()).into();
        Self::with_roots(Roots { proc: "/proc".into(), sys: "/sys".into(), home })
    }

    /// For looks that come now and then, such as those of a task. It keeps no files open in between, so a
    /// program can have it beside the probe that looks every second. Two of those would use up all the files
    /// that Linux lets a program open, which are usually 1024.
    #[must_use]
    pub fn for_rare_looks(mut self) -> Self {
        self.processes.keep_nothing_open();
        self
    }

    fn with_roots(roots: Roots) -> Result<Self, ProbeError> {
        let failed = |source| ProbeError { what: PROCESSES, source };
        let snapshot = Snapshot {
            taken_at: SystemTime::now(),
            machine: Machine::default(),
            processes: Vec::new(),
            listeners: Vec::new(),
        };
        Ok(Self {
            snapshot,
            machine: MachineReader::new(&roots.proc, &roots.sys, roots.home)
                .map_err(|source| ProbeError { what: MACHINE, source })?,
            sensors: Sensors::new(&roots.sys),
            processes: ProcessTable::new(&roots.proc).map_err(failed)?,
            sockets: RefCell::new(Sockets::new(&roots.proc).map_err(failed)?),
            cgroups: Cgroups::new(&roots.sys.join("fs/cgroup")),
            holders: Holders::new(&roots.proc, current_uid()).map_err(failed)?,
            details: RefCell::new(Details::new(&roots.proc).map_err(failed)?),
            rated_at: None,
        })
    }

    fn read_listeners(&mut self) -> Result<(), ProbeError> {
        let Snapshot { listeners, processes, .. } = &mut self.snapshot;
        let sockets = self.sockets.get_mut().list(LISTENING, &[])?;
        listeners.clear();
        listeners.extend(sockets.iter().filter_map(listener));
        listeners.sort_unstable_by_key(|listener| (listener.port, listener.address, listener.inode));
        let ids: Vec<u64> = listeners.iter().map(|listener| listener.cgroup_id).collect();
        let path = self.cgroups.paths(&ids);
        for listener in &mut *listeners {
            listener.cgroup = path(listener.cgroup_id);
        }
        self.holders.fill(listeners, processes);
        Ok(())
    }
}

fn listener(socket: &Socket) -> Option<Listener> {
    Some(Listener {
        port: socket.id.port()?,
        address: socket.id.address(),
        uid: socket.uid,
        inode: socket.inode,
        cgroup_id: socket.cgroup_id,
        cgroup: None,
        waiting: socket.unread,
        holders: Vec::new(),
    })
}

impl Probe for KernelProbe {
    fn refresh(&mut self) -> Result<(), ProbeError> {
        let now = Instant::now();
        let is_first = self.rated_at.is_none();
        let elapsed = self.rated_at.map(|before| now - before).filter(|time| *time >= SHORTEST_RATE);
        if is_first || elapsed.is_some() {
            self.rated_at = Some(now);
        }
        self.sensors.ask();
        let Snapshot { machine, processes, .. } = &mut self.snapshot;
        self.machine.refresh(machine, elapsed).map_err(|source| ProbeError { what: MACHINE, source })?;
        self.processes
            .refresh(processes, machine.cores, elapsed)
            .map_err(|source| ProbeError { what: PROCESSES, source })?;
        self.details.get_mut().keep_only(processes);
        self.read_listeners()?;
        let patience = if is_first { FIRST_WAIT.saturating_sub(now.elapsed()) } else { Duration::ZERO };
        self.sensors.collect(patience);
        self.snapshot.machine.temperature = self.sensors.temperature;
        self.snapshot.machine.battery = self.sensors.battery;
        self.snapshot.taken_at = SystemTime::now();
        Ok(())
    }

    fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }

    fn details(&self, process: ProcessKey) -> Option<Arc<ProcessDetails>> {
        self.details.borrow_mut().of(process)
    }

    fn visitors(&self, ports: &[Port]) -> Result<BTreeMap<Port, u32>, ProbeError> {
        self.visitors_from_outside(ports, &[])
    }

    fn visitors_from_outside(
        &self,
        ports: &[Port],
        cgroup_ids: &[u64],
    ) -> Result<BTreeMap<Port, u32>, ProbeError> {
        let mut visitors: BTreeMap<Port, u32> = ports.iter().map(|&port| (port, 0)).collect();
        if visitors.is_empty() {
            return Ok(visitors);
        }
        // Both ends of a connection inside the laptop are in this list, but only the server's end has the
        // port on its own side. The kernel must not leave out the visitor's end when its cgroup matters.
        let mut sockets = self.sockets.borrow_mut();
        let found = sockets.list(CONNECTED, if cgroup_ids.is_empty() { ports } else { &[] })?;
        let inside: HashSet<(u64, [SocketAddr; 2])> = found
            .iter()
            .filter(|socket| cgroup_ids.contains(&socket.cgroup_id))
            .map(|socket| (socket.cgroup_id, socket.id.ends()))
            .collect();
        for socket in found {
            let [here, there] = socket.id.ends();
            if inside.contains(&(socket.cgroup_id, [there, here])) {
                continue;
            }
            if let Some(count) = socket.id.port().and_then(|port| visitors.get_mut(&port)) {
                *count += 1;
            }
        }
        Ok(visitors)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::tree;

    #[test]
    fn says_what_is_missing() {
        let roots = |proc: &tempfile::TempDir| Roots {
            proc: proc.path().into(),
            sys: "/nowhere".into(),
            home: "/nowhere".into(),
        };
        let error = KernelProbe::with_roots(roots(&tree(&[]))).err().unwrap().to_string();
        assert!(error.starts_with("Could not read memory and processor use from the kernel"), "{error}");
        let error = KernelProbe::with_roots(Roots { proc: "/nowhere".into(), ..roots(&tree(&[])) }).err();
        assert!(error.is_some());
    }

    #[test]
    fn works_without_everything_that_a_laptop_may_lack() {
        let proc = tree(&[
            ("stat", "cpu 1 0 0 1\ncpu0 1 0 0 1\nintr 0\n"),
            ("meminfo", "MemTotal: 10 kB\nMemAvailable: 4 kB\n"),
            ("8/stat", "8 (node) S 1 8 8 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 5 0 0 0\n"),
        ]);
        let roots = Roots { proc: proc.path().into(), sys: "/nowhere".into(), home: "/nowhere".into() };
        let mut probe = KernelProbe::with_roots(roots).unwrap();
        probe.refresh().unwrap();
        let Snapshot { machine, processes, .. } = probe.snapshot();
        assert_eq!((machine.cores, machine.memory.used, processes.len()), (1, 6 << 10, 1));
        assert_eq!((machine.temperature, machine.battery), (None, None));
    }
}
