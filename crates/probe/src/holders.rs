use std::{
    collections::HashMap,
    fmt::Write as _,
    io,
    os::fd::OwnedFd,
    path::Path,
    time::{Duration, Instant},
};

use kennel_core::{Listener, Process, ProcessKey};
use rustix::fs::{CWD, readlinkat_raw};

use crate::files::{list_numbers, number, open_folder};

/// How long an answer counts. A running program can hand its socket to another one at any time.
const TRUST: Duration = Duration::from_secs(10);

/// Finds the processes that hold a socket.
///
/// The kernel only tells it the other way round, so this goes through the open files of every process.
/// Nothing else in a refresh takes as long, so the answers are kept.
pub struct Holders {
    proc: OwnedFd,
    uid: u32,
    known: HashMap<u32, Vec<ProcessKey>>,
    walked_at: Option<Instant>,
    path: String,
    space: Vec<u8>,
    files: Vec<u32>,
}

impl Holders {
    pub fn new(proc: &Path, uid: u32) -> io::Result<Self> {
        Ok(Self {
            proc: open_folder(CWD, proc)?,
            uid,
            known: HashMap::new(),
            walked_at: None,
            path: String::new(),
            space: Vec::new(),
            files: Vec::new(),
        })
    }

    /// Fill in the holders of these listeners, oldest first. `processes` must be sorted by pid.
    pub fn fill(&mut self, listeners: &mut [Listener], processes: &[Process]) {
        let lives = |key: &ProcessKey| {
            let place = processes.binary_search_by_key(&key.pid, |process| process.key.pid);
            place.ok().and_then(|place| processes.get(place)).is_some_and(|process| process.key == *key)
        };
        let known = |inode| self.known.get(inode).is_some_and(|holders| holders.iter().all(lives));
        let recent = self.walked_at.is_some_and(|at| at.elapsed() < TRUST);
        if !recent || !listeners.iter().all(|listener| known(&listener.inode)) {
            self.walk(listeners, processes);
        }
        for listener in listeners {
            listener.holders = self.known.get(&listener.inode).cloned().unwrap_or_default();
        }
    }

    fn walk(&mut self, listeners: &[Listener], processes: &[Process]) {
        self.known = listeners.iter().map(|listener| (listener.inode, Vec::new())).collect();
        self.walked_at = Some(Instant::now());
        // The kernel shows the open files of a process only to its owner and to root.
        for process in processes.iter().filter(|process| self.uid == 0 || process.uid == self.uid) {
            self.path.clear();
            let _ = write!(self.path, "{}/fd", process.key.pid);
            let Ok(folder) = open_folder(&self.proc, &self.path) else { continue };
            if list_numbers(&folder, &mut self.space, &mut self.files).is_err() {
                continue;
            }
            for file in &self.files {
                self.path.clear();
                let _ = write!(self.path, "{file}");
                let mut target = [0; 32];
                if readlinkat_raw(&folder, &self.path, &mut target[..]).is_err() {
                    continue;
                }
                let Some(inode) = target.strip_prefix(b"socket:[") else { continue };
                if let Some(holders) = self.known.get_mut(&(number(inode) as u32))
                    && holders.last() != Some(&process.key)
                {
                    holders.push(process.key);
                }
            }
        }
        for holders in self.known.values_mut() {
            holders.sort_unstable_by_key(|holder| (holder.start_ticks, holder.pid));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, os::unix::fs::symlink, time::SystemTime};

    use tempfile::TempDir;

    use super::*;

    /// A pretend `/proc` where process `pid` started at `10000 - pid`.
    struct Proc(TempDir, Vec<Process>);

    impl Proc {
        fn new() -> Self {
            Self(TempDir::new().unwrap(), Vec::new())
        }

        fn add(&mut self, pid: u32, uid: u32, files: &[&str]) {
            let folder = self.0.path().join(format!("{pid}/fd"));
            fs::create_dir_all(&folder).unwrap();
            for (number, target) in files.iter().enumerate() {
                symlink(target, folder.join(number.to_string())).unwrap();
            }
            self.1.push(Process {
                key: ProcessKey { pid, start_ticks: u64::from(10_000 - pid) },
                parent: 1,
                group: pid,
                session: pid,
                has_terminal: false,
                uid,
                name: "node".into(),
                started_at: SystemTime::UNIX_EPOCH,
                cpu: 0.0,
                resident: 0,
                shared: 0,
            });
        }

        fn end(&mut self, pid: u32) {
            fs::remove_dir_all(self.0.path().join(pid.to_string())).unwrap();
            self.1.retain(|process| process.key.pid != pid);
        }
    }

    fn listener(inode: u32) -> Listener {
        Listener {
            port: 3000.try_into().unwrap(),
            address: [0, 0, 0, 0].into(),
            uid: 1000,
            inode,
            cgroup_id: 0,
            cgroup: None,
            waiting: 0,
            holders: Vec::new(),
        }
    }

    fn pids(listener: &Listener) -> Vec<u32> {
        listener.holders.iter().map(|holder| holder.pid).collect()
    }

    #[test]
    fn finds_every_holder_oldest_first() {
        let mut proc = Proc::new();
        proc.add(10, 1000, &["/dev/null", "socket:[77]", "pipe:[78]", "socket:[77]"]);
        proc.add(11, 1000, &["socket:[770]", "socket:[77]"]);
        proc.add(12, 0, &["socket:[78]"]);
        let mut listeners = [listener(77), listener(78)];
        Holders::new(proc.0.path(), 1000).unwrap().fill(&mut listeners, &proc.1);
        assert_eq!((pids(&listeners[0]), pids(&listeners[1])), (vec![11, 10], vec![]));
        Holders::new(proc.0.path(), 0).unwrap().fill(&mut listeners, &proc.1);
        assert_eq!(pids(&listeners[1]), [12], "root sees the processes of others");
    }

    #[test]
    fn looks_again_only_when_something_changed() {
        let mut proc = Proc::new();
        proc.add(10, 1000, &["socket:[77]"]);
        proc.add(11, 1000, &["socket:[77]"]);
        let mut holders = Holders::new(proc.0.path(), 1000).unwrap();
        let mut listeners = vec![listener(77)];
        holders.fill(&mut listeners, &proc.1);
        proc.add(12, 1000, &["socket:[77]", "socket:[99]"]);
        holders.fill(&mut listeners, &proc.1);
        assert_eq!(pids(&listeners[0]), [11, 10], "nothing says that there is a new holder");

        listeners.push(listener(99));
        holders.fill(&mut listeners, &proc.1);
        assert_eq!((pids(&listeners[0]), pids(&listeners[1])), (vec![12, 11, 10], vec![12]));

        proc.end(11);
        holders.fill(&mut listeners, &proc.1);
        assert_eq!(pids(&listeners[0]), [12, 10]);

        proc.add(13, 1000, &["socket:[77]"]);
        holders.walked_at = Instant::now().checked_sub(TRUST);
        holders.fill(&mut listeners, &proc.1);
        assert_eq!(pids(&listeners[0]), [13, 12, 10], "answers don't count for ever");
    }
}
