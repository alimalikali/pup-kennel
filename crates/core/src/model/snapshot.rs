use std::{net::IpAddr, sync::Arc, time::SystemTime};

use super::{Machine, Port, Process, ProcessKey};

/// Everything the kernel said in one refresh.
#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    /// When the refresh happened.
    pub taken_at: SystemTime,
    /// Processor, memory, disk, network, temperature and battery.
    pub machine: Machine,
    /// Every process, sorted by pid.
    pub processes: Vec<Process>,
    /// Every TCP socket that waits for visitors. A program that listens on IPv4 and IPv6 has two.
    pub listeners: Vec<Listener>,
}

impl Snapshot {
    /// The process with this number, if it was there during the refresh.
    pub fn process(&self, pid: u32) -> Option<&Process> {
        self.processes
            .binary_search_by_key(&pid, |process| process.key.pid)
            .ok()
            .map(|index| &self.processes[index])
    }
}

/// A TCP socket that waits for visitors.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listener {
    /// The port.
    pub port: Port,
    /// The address it listens on. `0.0.0.0` and `::` mean every network the laptop is on.
    pub address: IpAddr,
    /// Owner of the socket.
    pub uid: u32,
    /// The socket's number, which `/proc/<pid>/fd` also shows.
    pub inode: u32,
    /// Number of the cgroup that opened the socket, equal to the inode of that cgroup's folder.
    /// 0 when the kernel does not say.
    pub cgroup_id: u64,
    /// The path of that cgroup, such as `/system.slice/postgresql.service`. It is readable for the
    /// services of other users too, so it can name a holder that `holders` can't.
    pub cgroup: Option<Arc<str>>,
    /// Visitors that connected and were not answered yet.
    pub waiting: u32,
    /// The processes that hold the socket, oldest first. Empty when they belong to another user,
    /// because the kernel hides them.
    pub holders: Vec<ProcessKey>,
}
