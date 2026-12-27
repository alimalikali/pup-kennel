use std::{
    collections::HashMap,
    ffi::OsString,
    io,
    os::{fd::OwnedFd, unix::ffi::OsStringExt},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use kennel_core::{Process, ProcessDetails, ProcessKey};
use rustix::fs::{CWD, readlinkat};

use crate::{
    agent::agent_in,
    files::{open_file, open_folder, read_again},
    stat::Stat,
    ticks::age,
};

/// Programs set their title and change their folder right after the start, so what was read from a
/// younger process may be out of date soon.
const SETTLED: Duration = Duration::from_secs(5);

/// What the kernel puts behind the name of a file that is gone.
const DELETED: &[u8] = b" (deleted)";

/// Reads the facts that only few processes need, and keeps them for as long as the process lives.
pub struct Details {
    proc: OwnedFd,
    known: HashMap<ProcessKey, Entry>,
    text: Vec<u8>,
}

struct Entry {
    details: Arc<ProcessDetails>,
    settled: bool,
}

impl Details {
    pub fn new(proc: &Path) -> io::Result<Self> {
        Ok(Self { proc: open_folder(CWD, proc)?, known: HashMap::new(), text: Vec::new() })
    }

    /// Forget the processes that are gone. `processes` must be sorted by pid.
    pub fn keep_only(&mut self, processes: &[Process]) {
        self.known.retain(|key, _| processes.binary_search_by_key(key, |process| process.key).is_ok());
    }

    /// `None` once the process is gone.
    pub fn of(&mut self, key: ProcessKey) -> Option<Arc<ProcessDetails>> {
        if let Some(entry) = self.known.get(&key).filter(|entry| entry.settled) {
            return Some(entry.details.clone());
        }
        let settled = age(key.start_ticks) >= SETTLED;
        let Some(details) = self.read(key) else {
            self.known.remove(&key);
            return None;
        };
        let details = Arc::new(details);
        self.known.insert(key, Entry { details: details.clone(), settled });
        Some(details)
    }

    fn read(&mut self, key: ProcessKey) -> Option<ProcessDetails> {
        // Everything is read through the process's own folder. Once open, it never shows a later process
        // with the same number.
        let folder = open_folder(&self.proc, key.pid.to_string()).ok()?;
        let line = read_again(&open_file(&folder, "stat").ok()?, &mut self.text).ok()?;
        if Stat::parse(line)?.start_ticks != key.start_ticks {
            return None;
        }
        let args = open_file(&folder, "cmdline")
            .ok()
            .and_then(|file| read_again(&file, &mut self.text).ok().map(split_args));
        Some(ProcessDetails {
            args: args.unwrap_or_default(),
            exe: link(&folder, "exe"),
            cwd: link(&folder, "cwd"),
            agent: open_file(&folder, "environ").ok().as_ref().and_then(agent_in),
        })
    }
}

/// Arguments end with a zero byte. Programs that write a title over them, as npm does, leave zero bytes
/// and spaces behind it.
fn split_args(line: &[u8]) -> Vec<String> {
    let end = line.iter().rposition(|byte| !matches!(byte, 0 | b' ')).map_or(0, |last| last + 1);
    let line = line.get(..end).unwrap_or_default();
    if line.is_empty() {
        return Vec::new();
    }
    line.split(|&byte| byte == 0).map(|arg| String::from_utf8_lossy(arg).into_owned()).collect()
}

/// Where a link of the kernel points. The kernel marks files that were deleted or replaced since, but
/// the place is what counts here.
fn link(folder: &OwnedFd, name: &str) -> Option<PathBuf> {
    let mut target = readlinkat(folder, name, Vec::new()).ok()?.into_bytes();
    if target.ends_with(DELETED) {
        target.truncate(target.len() - DELETED.len());
    }
    Some(OsString::from_vec(target).into())
}

#[cfg(test)]
mod tests {
    use std::{fs, os::unix::fs::symlink};

    use tempfile::TempDir;

    use super::*;

    #[test]
    fn splits_arguments_and_trims_what_a_title_leaves_behind() {
        for (line, expected) in [
            (&b"node\0server.js\0"[..], vec!["node", "server.js"]),
            (b"npm run dev\0\0\0\0\0\0", vec!["npm run dev"]),
            (b"npm run dev      \0", vec!["npm run dev"]),
            (b"next-server (v15.1.0)", vec!["next-server (v15.1.0)"]),
            (b"sh\0\0-c\0echo  a\0", vec!["sh", "", "-c", "echo  a"]),
            (b"bad\xff\0", vec!["bad\u{fffd}"]),
            (b"\0 \0", vec![]),
            (b"", vec![]),
        ] {
            assert_eq!(split_args(line), expected, "{line:?}");
        }
    }

    fn write(proc: &TempDir, start_ticks: u64, args: &str) {
        let folder = proc.path().join("8");
        fs::create_dir_all(&folder).unwrap();
        let rest = format!("S 1 8 8 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 {start_ticks} 0 1 0");
        fs::write(folder.join("stat"), format!("8 (node) {rest}")).unwrap();
        fs::write(folder.join("cmdline"), args).unwrap();
    }

    #[test]
    fn answers_are_kept_until_the_process_is_gone() {
        let proc = TempDir::new().unwrap();
        write(&proc, 5, "node\0a.js\0");
        symlink("/opt/node (deleted)", proc.path().join("8/exe")).unwrap();
        let key = ProcessKey { pid: 8, start_ticks: 5 };
        let mut details = Details::new(proc.path()).unwrap();
        let first = details.of(key).unwrap();
        assert_eq!(first.args, ["node", "a.js"]);
        assert_eq!(
            (first.exe.as_deref(), &first.cwd, first.agent),
            (Some(Path::new("/opt/node")), &None, None)
        );
        write(&proc, 5, "changed\0");
        assert!(Arc::ptr_eq(&first, &details.of(key).unwrap()));
        details.keep_only(&[]);
        assert_eq!(details.of(key).unwrap().args, ["changed"]);
        assert_eq!(details.of(ProcessKey { pid: 8, start_ticks: 6 }), None, "the number was used again");
        assert_eq!(details.of(ProcessKey { pid: 9, start_ticks: 5 }), None);
    }

    #[test]
    fn a_young_process_is_read_again() {
        let proc = TempDir::new().unwrap();
        let key = ProcessKey { pid: 8, start_ticks: crate::ticks::since_boot() };
        write(&proc, key.start_ticks, "sh\0-c\0npm run dev\0");
        let mut details = Details::new(proc.path()).unwrap();
        assert_eq!(details.of(key).unwrap().args.len(), 3);
        write(&proc, key.start_ticks, "npm run dev\0\0\0");
        assert_eq!(details.of(key).unwrap().args, ["npm run dev"]);
        fs::remove_dir_all(proc.path().join("8")).unwrap();
        assert_eq!(details.of(key), None);
    }
}
