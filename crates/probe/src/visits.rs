use std::{io, net::TcpListener};

use kennel_core::{
    ProjectId,
    traits::{ProbeError, VisitSensor},
};

use crate::sock_diag::{CONNECTED, LISTENING, SockDiag, Socket, SocketId};

/// A request has at least this many bytes. The live-reload pings of an open page have 6 to 50.
const REQUEST: u32 = 100;

/// Notices visitors of sleeping projects.
///
/// It only asks the kernel what waits for them. The projects themselves notice nothing.
pub struct KernelVisitSensor {
    netlink: SockDiag,
    asleep: Vec<Asleep>,
    found: Vec<Socket>,
}

struct Asleep {
    project: ProjectId,
    cgroup_id: u64,
    /// The connections that were open when it fell asleep, with the unread bytes seen so far.
    connections: Vec<(SocketId, u32)>,
}

impl KernelVisitSensor {
    /// Fails when this kernel can't tell which project a port belongs to. A project must not sleep then,
    /// because nobody would notice its visitors.
    pub fn new() -> Result<Self, ProbeError> {
        let mut netlink = SockDiag::new().map_err(failed)?;
        if !names_owners(&mut netlink).map_err(failed)? {
            return Err(failed(io::ErrorKind::Unsupported.into()));
        }
        Ok(Self { netlink, asleep: Vec::new(), found: Vec::new() })
    }
}

fn failed(source: io::Error) -> ProbeError {
    ProbeError { what: "the visitors of sleeping projects", source }
}

/// Whether the kernel says which cgroup opened a port, found out with a port of our own.
pub fn names_owners(netlink: &mut SockDiag) -> io::Result<bool> {
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let port = listener.local_addr()?.port();
    let mut found = Vec::new();
    netlink.list(LISTENING, &[], &mut found)?;
    let own = found.iter().find(|socket| socket.id.port().is_some_and(|it| it.get() == port));
    Ok(own.is_some_and(|socket| socket.cgroup_id != 0))
}

impl VisitSensor for KernelVisitSensor {
    fn attend(&mut self, project: &ProjectId, cgroup_id: u64) -> Result<(), ProbeError> {
        self.release(project);
        self.netlink.list(LISTENING | CONNECTED, &[], &mut self.found).map_err(failed)?;
        let own = || self.found.iter().filter(|socket| socket.cgroup_id == cgroup_id);
        let ports: Vec<_> = own().filter(|socket| socket.listens).map(|socket| socket.id.port()).collect();
        // Connections that the project opened itself, for example to a database, are no visitors. What is
        // unread already counts at the next look: a request may have come since the project fell asleep.
        let connections = own()
            .filter(|socket| !socket.listens && ports.contains(&socket.id.port()))
            .map(|socket| (socket.id, 0))
            .collect();
        self.asleep.push(Asleep { project: project.clone(), cgroup_id, connections });
        Ok(())
    }

    fn release(&mut self, project: &ProjectId) {
        self.asleep.retain(|asleep| asleep.project != *project);
    }

    fn visited(&mut self) -> Result<Vec<ProjectId>, ProbeError> {
        if self.asleep.is_empty() {
            return Ok(Vec::new());
        }
        // Asking for each listener would be cheaper, but it only finds one of several that share a port. The
        // whole list takes about 0.01 ms.
        self.netlink.list(LISTENING, &[], &mut self.found).map_err(failed)?;
        let waits = |cgroup_id: u64| {
            self.found.iter().any(|socket| socket.cgroup_id == cgroup_id && socket.unread > 0)
        };
        let mut visited: Vec<bool> = self.asleep.iter().map(|asleep| waits(asleep.cgroup_id)).collect();

        let ids: Vec<_> =
            self.asleep.iter().flat_map(|asleep| &asleep.connections).map(|(id, _)| *id).collect();
        self.netlink.look_up(&ids, &mut self.found).map_err(failed)?;
        // The answers come in the order of the questions, without the connections that are gone.
        let mut answers = self.found.iter().peekable();
        for (asleep, visited) in self.asleep.iter_mut().zip(&mut visited) {
            asleep.connections.retain_mut(|(id, unread)| {
                let Some(socket) = answers.next_if(|socket| socket.id == *id) else { return false };
                *visited |= socket.unread.saturating_sub(*unread) >= REQUEST;
                *unread = socket.unread;
                true
            });
        }
        let visited = self.asleep.iter().zip(visited).filter(|(_, visited)| *visited);
        Ok(visited.map(|(asleep, _)| asleep.project.clone()).collect())
    }
}
