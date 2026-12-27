use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use rustix::fs::{AtFlags, CWD, FileType, RawDir, fstat, statat};

use crate::files::open_folder;

/// A number without a folder is looked for again after this time.
const REMEMBER_MISS: Duration = Duration::from_secs(30);

/// Finds the path of a cgroup by its number, which is the inode number of its folder.
pub struct Cgroups {
    root: PathBuf,
    known: HashMap<u64, Entry>,
}

struct Entry {
    path: Option<Arc<str>>,
    looked_at: Instant,
}

impl Cgroups {
    pub fn new(root: &Path) -> Self {
        // Systems that still use the first version of cgroups keep the second one in a folder of its own.
        let second = root.join("unified");
        let root = if second.join("cgroup.controllers").exists() { second } else { root.to_owned() };
        Self { root, known: HashMap::new() }
    }

    /// The path of each of these cgroups, such as `/system.slice/postgresql.service`.
    ///
    /// Call it with all numbers that matter now. Others are forgotten.
    pub fn paths(&mut self, ids: &[u64]) -> impl Fn(u64) -> Option<Arc<str>> {
        self.known.retain(|id, entry| {
            ids.contains(id) && (entry.path.is_some() || entry.looked_at.elapsed() < REMEMBER_MISS)
        });
        if ids.iter().any(|id| *id != 0 && !self.known.contains_key(id)) {
            let looked_at = Instant::now();
            for &id in ids {
                self.known.entry(id).or_insert(Entry { path: None, looked_at });
            }
            self.walk();
        }
        |id| self.known.get(&id)?.path.clone()
    }

    /// Go through the whole tree once and note the path of every number that has none yet.
    fn walk(&mut self) {
        let mut open = self.known.values().filter(|entry| entry.path.is_none()).count();
        let mut note = |id: u64, path: &str| {
            if let Some(entry) = self.known.get_mut(&id).filter(|entry| entry.path.is_none()) {
                entry.path = Some(path.into());
                open -= 1;
            }
            open > 0
        };
        let Ok(root) = open_folder(CWD, &self.root) else { return };
        if !note(fstat(&root).map_or(0, |stat| stat.st_ino), "/") {
            return;
        }
        let mut space = Vec::with_capacity(32 * 1024);
        let mut folders = vec![String::new()];
        while let Some(path) = folders.pop() {
            // A cgroup that is gone in the meantime is no loss.
            let Ok(folder) = open_folder(&root, format!(".{path}")) else { continue };
            let mut entries = RawDir::new(&folder, space.spare_capacity_mut());
            while let Some(Ok(entry)) = entries.next() {
                let name = entry.file_name();
                if entry.file_type() != FileType::Directory || matches!(name.to_bytes(), b"." | b"..") {
                    continue;
                }
                let path = format!("{path}/{}", name.to_string_lossy());
                if !note(entry.ino(), &path) {
                    return;
                }
                // Two links mean that there are no folders in it. Most cgroups are like that, and
                // asking is six times cheaper than listing their dozens of files.
                if statat(&folder, name, AtFlags::empty()).is_ok_and(|stat| stat.st_nlink != 2) {
                    folders.push(path);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, os::unix::fs::MetadataExt};

    use tempfile::TempDir;

    use super::*;

    fn number(folder: &Path) -> u64 {
        fs::metadata(folder).unwrap().ino()
    }

    #[test]
    fn finds_folders_by_their_number() {
        let root = TempDir::new().unwrap();
        let deep = root.path().join("user.slice/user@1000.service/app.slice/kennel-a.service");
        fs::create_dir_all(&deep).unwrap();
        fs::create_dir_all(root.path().join("system.slice/postgresql.service")).unwrap();
        let ids =
            [number(root.path()), number(&deep), number(&root.path().join("system.slice")), 0, u64::MAX];
        let mut cgroups = Cgroups::new(root.path());
        let found = ids.map(cgroups.paths(&ids));
        let found = found.each_ref().map(Option::as_deref);
        let expected = [
            Some("/"),
            Some("/user.slice/user@1000.service/app.slice/kennel-a.service"),
            Some("/system.slice"),
            None,
            None,
        ];
        assert_eq!(found, expected);
    }

    #[test]
    fn uses_the_second_version_when_both_are_there() {
        let root = TempDir::new().unwrap();
        let group = root.path().join("unified/a.slice");
        fs::create_dir_all(&group).unwrap();
        fs::write(root.path().join("unified/cgroup.controllers"), "").unwrap();
        let id = number(&group);
        assert_eq!(Cgroups::new(root.path()).paths(&[id])(id).as_deref(), Some("/a.slice"));
    }

    #[test]
    fn a_miss_does_not_cost_a_walk_each_time() {
        let (root, elsewhere) = (TempDir::new().unwrap(), TempDir::new_in("/tmp").unwrap());
        let (outside, inside) = (elsewhere.path().join("a"), root.path().join("a"));
        fs::create_dir(&outside).unwrap();
        let id = number(&outside);
        let mut cgroups = Cgroups::new(root.path());
        assert_eq!(cgroups.paths(&[id])(id), None);
        fs::rename(&outside, &inside).unwrap();
        assert_eq!(cgroups.paths(&[id])(id), None, "the miss is remembered");
        let other = u64::MAX;
        assert_eq!(cgroups.paths(&[id, other])(id).as_deref(), Some("/a"), "another number was unknown");
        fs::remove_dir(&inside).unwrap();
        assert_eq!(cgroups.paths(&[id])(id).as_deref(), Some("/a"), "a socket can outlive its cgroup");
    }
}
