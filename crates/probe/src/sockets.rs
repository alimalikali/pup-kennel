use std::{io, os::fd::OwnedFd, path::Path};

use kennel_core::{Port, traits::ProbeError};
use rustix::fs::CWD;

use crate::{
    files::{open_file, open_folder, read_again},
    net_files,
    sock_diag::{SockDiag, Socket},
};

/// Lists TCP sockets over netlink, or from the slower files of `/proc/net` where that is refused.
pub struct Sockets {
    netlink: Option<SockDiag>,
    proc: OwnedFd,
    found: Vec<Socket>,
    text: Vec<u8>,
}

impl Sockets {
    pub fn new(proc: &Path) -> io::Result<Self> {
        Ok(Self {
            netlink: SockDiag::new().ok(),
            proc: open_folder(CWD, proc)?,
            found: Vec::new(),
            text: Vec::new(),
        })
    }

    /// The sockets in these states. `ports` lets the kernel leave out others early, but some may still
    /// be among them.
    pub fn list(&mut self, states: u32, ports: &[Port]) -> Result<&[Socket], ProbeError> {
        let answered = match &mut self.netlink {
            Some(netlink) => netlink.list(states, ports, &mut self.found).is_ok(),
            None => false,
        };
        if !answered {
            self.read_files(states).map_err(|source| ProbeError { what: "the list of ports", source })?;
        }
        Ok(&self.found)
    }

    fn read_files(&mut self, states: u32) -> io::Result<()> {
        self.found.clear();
        for name in ["net/tcp", "net/tcp6"] {
            match open_file(&self.proc, name) {
                Ok(file) => net_files::read(read_again(&file, &mut self.text)?, states, &mut self.found),
                // There is no such file while IPv6 is turned off.
                Err(error) if name == "net/tcp6" && error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use super::*;
    use crate::sock_diag::LISTENING;

    #[test]
    fn the_files_say_the_same_as_netlink() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = Port::try_from(listener.local_addr().unwrap().port()).unwrap();
        let mut sockets = Sockets::new(Path::new("/proc")).unwrap();
        let mut look = || {
            let found = sockets.list(LISTENING, &[]).unwrap();
            let socket = found.iter().find(|socket| socket.id.port() == Some(port)).unwrap();
            let seen = (socket.id.address(), socket.uid, socket.inode, socket.listens, socket.unread);
            sockets.netlink = None;
            seen
        };
        assert_eq!(look(), look());
    }

    #[test]
    fn says_what_could_not_be_read() {
        let folder = tempfile::TempDir::new().unwrap();
        let mut sockets = Sockets { netlink: None, ..Sockets::new(folder.path()).unwrap() };
        let error = sockets.list(LISTENING, &[]).unwrap_err();
        assert!(error.to_string().starts_with("Could not read the list of ports from the kernel"), "{error}");
    }
}
