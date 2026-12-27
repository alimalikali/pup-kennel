use std::{
    cell::RefCell,
    collections::BTreeMap,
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
    processes::ProcessTable,
    sock_diag::{CONNECTED, LISTENING, Socket},
    sockets::Sockets,
};

/// The kernel counts processor time in steps of 10 ms, so a rate over less time than this says little.
const SHORTEST_RATE: Duration = Duration::from_millis(100);

/// Where the kernel shows its files. Tests put folders of their own in these places.
struct Roots {
    proc: PathBuf,
    cgroup: PathBuf,
}

/// Sees everything on this laptop that a normal user may see.
pub struct KernelProbe {
    snapshot: Snapshot,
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
        Self::with_roots(&Roots { proc: "/proc".into(), cgroup: "/sys/fs/cgroup".into() })
    }

    fn with_roots(roots: &Roots) -> Result<Self, ProbeError> {
        let failed = |source| ProbeError { what: "the list of processes", source };
        let snapshot = Snapshot {
            taken_at: SystemTime::now(),
            machine: Machine::default(),
            processes: Vec::new(),
            listeners: Vec::new(),
        };
        Ok(Self {
            snapshot,
            processes: ProcessTable::new(&roots.proc, 4).map_err(failed)?,
            sockets: RefCell::new(Sockets::new(&roots.proc).map_err(failed)?),
            cgroups: Cgroups::new(&roots.cgroup),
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
        let elapsed = self.rated_at.map(|before| now - before).filter(|time| *time >= SHORTEST_RATE);
        if elapsed.is_some() || self.rated_at.is_none() {
            self.rated_at = Some(now);
        }
        self.processes
            .refresh(&mut self.snapshot.processes, elapsed)
            .map_err(|source| ProbeError { what: "the list of processes", source })?;
        self.details.get_mut().keep_only(&self.snapshot.processes);
        self.read_listeners()?;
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
        let mut visitors: BTreeMap<Port, u32> = ports.iter().map(|&port| (port, 0)).collect();
        if !visitors.is_empty() {
            // Both ends of a connection inside the laptop are in this list, but only the server's end
            // has the port on its own side.
            for socket in self.sockets.borrow_mut().list(CONNECTED, ports)? {
                if let Some(count) = socket.id.port().and_then(|port| visitors.get_mut(&port)) {
                    *count += 1;
                }
            }
        }
        Ok(visitors)
    }
}
