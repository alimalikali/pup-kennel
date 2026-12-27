//! What the kernel says about running projects, read from their cgroup folders.
//!
//! systemd gives every project a folder under the group [`crate::names::SLICE`]. Reading these files
//! costs a few microseconds each and needs no other program to answer.

use std::{
    ffi::CStr,
    io,
    os::fd::{AsFd, BorrowedFd, OwnedFd},
    path::{Path, PathBuf},
};

use kennel_core::{ProjectId, Unit};
use rustix::{
    buffer::spare_capacity,
    fs::{CWD, Dir, DirEntry, Mode, OFlags, fstat, openat},
    io::{Errno, read, retry_on_intr},
    path::Arg,
    process::getuid,
};

use crate::names;

/// Enough for every file but the list of processes of a very large project, which grows it.
const BUFFER: usize = 8 * 1024;

/// The folder of everything that the user's own systemd runs.
pub fn folder_of_user() -> PathBuf {
    let uid = getuid().as_raw();
    format!("/sys/fs/cgroup/user.slice/user-{uid}.slice/user@{uid}.service").into()
}

/// Whether the processes of a project get processor time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rest {
    Awake,
    /// The kernel has been told, but some process has not stopped or gone on yet.
    Between,
    Asleep,
}

/// Memory of a project, in bytes.
#[derive(Clone, Copy, Debug)]
pub struct Used {
    /// Everything, also what Linux keeps of its files.
    pub all: u64,
    /// What exists nowhere else, so it needs a place in swap.
    pub only_here: u64,
}

/// The folder that holds one cgroup folder per project.
#[derive(Clone, Debug)]
pub struct Cgroups {
    slice: PathBuf,
}

impl Cgroups {
    /// The folder of this user's projects.
    pub fn of_user() -> Self {
        Self::at(folder_of_user().join("app.slice").join(names::SLICE))
    }

    /// The same with any folder.
    pub fn at(slice: impl Into<PathBuf>) -> Self {
        Self { slice: slice.into() }
    }

    /// Where the projects' folders are.
    pub fn slice(&self) -> &Path {
        &self.slice
    }

    /// Every project that has processes now.
    pub fn units(&self) -> io::Result<Vec<Unit>> {
        let Some(slice) = open(CWD, &self.slice, OFlags::DIRECTORY)? else { return Ok(Vec::new()) };
        let mut units = Vec::new();
        let mut buffer = Vec::with_capacity(BUFFER);
        for entry in list(&slice)? {
            let Some(project) = entry.file_name().to_str().ok().and_then(names::project_of) else { continue };
            let Some(folder) = open(slice.as_fd(), entry.file_name(), OFlags::DIRECTORY)? else { continue };
            units.extend(read_unit(project, &folder, &mut buffer)?);
        }
        Ok(units)
    }

    /// Whether a project sleeps. `None` when it has no folder, so nothing of it runs.
    pub fn rest(&self, project: &ProjectId) -> io::Result<Option<Rest>> {
        let Some(folder) = self.folder(&names::unit_of(project))? else { return Ok(None) };
        let mut buffer = Vec::with_capacity(BUFFER);
        let told =
            read_file(folder.as_fd(), c"cgroup.freeze", &mut buffer)?.map(|text| sum_of(text, &[]) == 1);
        let stopped = read_file(folder.as_fd(), c"cgroup.events", &mut buffer)?
            .map(|text| sum_of(text, &["frozen"]) == 1);
        Ok(match (told, stopped) {
            (Some(true), Some(true)) => Some(Rest::Asleep),
            (Some(false), Some(false)) => Some(Rest::Awake),
            (Some(_), Some(_)) => Some(Rest::Between),
            _ => None,
        })
    }

    /// How much memory a project uses. `None` when it does not run or this Linux does not count it.
    pub fn memory(&self, project: &ProjectId) -> io::Result<Option<Used>> {
        let Some(folder) = self.folder(&names::unit_of(project))? else { return Ok(None) };
        let mut buffer = Vec::with_capacity(BUFFER);
        let all = read_file(folder.as_fd(), c"memory.current", &mut buffer)?.map(|text| sum_of(text, &[]));
        let only_here = read_file(folder.as_fd(), c"memory.stat", &mut buffer)?
            .map(|text| sum_of(text, &["anon", "shmem"]));
        Ok(all.zip(only_here).map(|(all, only_here)| Used { all, only_here }))
    }

    /// The file that takes requests to free a project's memory. `None` on Linux 5.18 and older.
    pub fn open_reclaim(&self, project: &ProjectId) -> io::Result<Option<OwnedFd>> {
        let path = self.slice.join(names::unit_of(project)).join("memory.reclaim");
        Ok(unless_gone(openat(CWD, path, OFlags::WRONLY | OFlags::CLOEXEC, Mode::empty()))?)
    }

    /// The processes of a unit. Empty when it has none or does not exist.
    pub fn pids(&self, unit: &str) -> io::Result<Vec<u32>> {
        let Some(folder) = self.folder(unit)? else { return Ok(Vec::new()) };
        Ok(read_pids(&folder, &mut Vec::with_capacity(BUFFER))?)
    }

    /// The folder of a unit, or `None` when it does not exist.
    pub fn folder(&self, unit: &str) -> io::Result<Option<OwnedFd>> {
        Ok(open(CWD, self.slice.join(unit), OFlags::DIRECTORY)?)
    }
}

/// The numbers of one project. `None` when it has no processes, or ended while we were reading.
fn read_unit(project: ProjectId, folder: &OwnedFd, buffer: &mut Vec<u8>) -> Result<Option<Unit>, Errno> {
    let mut number = |file: &CStr, keys: &[&str]| -> Result<u64, Errno> {
        Ok(read_file(folder.as_fd(), file, buffer)?.map_or(0, |text| sum_of(text, keys)))
    };
    let memory = number(c"memory.stat", &["anon", "shmem", "file_mapped"])?;
    let swapped = number(c"memory.swap.current", &[])?;
    let cpu_usec = number(c"cpu.stat", &["usage_usec"])?;
    // `cgroup.events` says when the last process has stopped. A process that waits for a slow disk
    // can delay that for long, and the project must not count as running meanwhile.
    let frozen = number(c"cgroup.freeze", &[])? == 1;
    let cgroup_id = fstat(folder)?.st_ino;
    // The processes come last: if the folder is still there now, it was there for every number above.
    let pids = read_pids(&folder, buffer)?;
    Ok((!pids.is_empty()).then_some(Unit { project, cgroup_id, frozen, pids, memory, swapped, cpu_usec }))
}

/// The processes in a cgroup folder and in every folder below it.
fn read_pids(folder: &OwnedFd, buffer: &mut Vec<u8>) -> Result<Vec<u32>, Errno> {
    let mut pids = Vec::new();
    if let Some(text) = read_file(folder.as_fd(), c"cgroup.procs", buffer)? {
        // The kernel writes 0 for a process that this program can't see.
        pids.extend(text.lines().filter_map(|line| line.parse::<u32>().ok()).filter(|pid| *pid != 0));
    }
    // A folder has one link for each folder in it, and two of its own. Listing it is the slowest step,
    // and projects almost never have folders below. Some file systems always say 1.
    if fstat(folder)?.st_nlink != 2 {
        for entry in list(folder)? {
            if !matches!(entry.file_name().to_bytes(), b"." | b"..") && entry.file_type().is_dir() {
                // One after the other, so that few files are open at once. Linux lets a program with
                // several threads wait for 10 ms and more each time it opens many.
                if let Some(below) = open(folder.as_fd(), entry.file_name(), OFlags::DIRECTORY)? {
                    pids.extend(read_pids(&below, buffer)?);
                }
            }
        }
    }
    Ok(pids)
}

/// Read a kernel file. `None` when it does not exist, or its cgroup is gone.
fn read_file<'b>(
    folder: BorrowedFd<'_>,
    name: &CStr,
    buffer: &'b mut Vec<u8>,
) -> Result<Option<&'b str>, Errno> {
    buffer.clear();
    let Some(file) = open(folder, name, OFlags::empty())? else { return Ok(None) };
    loop {
        buffer.reserve(BUFFER / 2);
        match unless_gone(retry_on_intr(|| read(&file, spare_capacity(buffer))))? {
            Some(0) => return Ok(std::str::from_utf8(buffer).ok()),
            Some(_) => {}
            None => return Ok(None),
        }
    }
}

/// Everything in a folder. Nothing when it is gone.
fn list(folder: &OwnedFd) -> Result<Vec<DirEntry>, Errno> {
    let entries = Dir::read_from(folder).and_then(Iterator::collect);
    Ok(unless_gone(entries)?.unwrap_or_default())
}

/// Open something for reading. `None` when it does not exist (any more).
fn open(folder: BorrowedFd<'_>, name: impl Arg, extra: OFlags) -> Result<Option<OwnedFd>, Errno> {
    unless_gone(openat(folder, name, OFlags::RDONLY | OFlags::CLOEXEC | extra, Mode::empty()))
}

/// `None` for the answers of a cgroup that ended, or that never had this file. A group that only
/// holds threads says `OPNOTSUPP`; its processes are listed in the group above.
fn unless_gone<T>(result: Result<T, Errno>) -> Result<Option<T>, Errno> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(Errno::NOENT | Errno::NODEV | Errno::NOTDIR | Errno::OPNOTSUPP) => Ok(None),
        Err(error) => Err(error),
    }
}

/// Add up the numbers of the lines that start with one of `keys`. Without keys, the file is one number.
fn sum_of(text: &str, keys: &[&str]) -> u64 {
    if keys.is_empty() {
        return text.trim_end().parse().unwrap_or(0);
    }
    text.lines()
        .filter_map(|line| line.split_once(' '))
        .filter(|(key, _)| keys.contains(key))
        .filter_map(|(_, value)| value.parse::<u64>().ok())
        .sum()
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    /// A folder with the files that Linux puts into a cgroup.
    fn pretend(folder: &Path, pids: &str) {
        fs::create_dir_all(folder).unwrap();
        fs::write(folder.join("cgroup.procs"), pids).unwrap();
        fs::write(folder.join("cgroup.freeze"), "0\n").unwrap();
        fs::write(folder.join("cgroup.events"), "populated 1\nfrozen 0\n").unwrap();
        fs::write(
            folder.join("memory.stat"),
            "anon 1000\nfile 900000\nkernel 7\nshmem 200\nfile_mapped 30\nanon_thp 5\nshmem_thp 6\n",
        )
        .unwrap();
        fs::write(folder.join("memory.swap.current"), "4096\n").unwrap();
        fs::write(folder.join("cpu.stat"), "usage_usec 123456\nuser_usec 100000\nsystem_usec 23456\n")
            .unwrap();
    }

    fn id(text: &str) -> ProjectId {
        text.parse().unwrap()
    }

    #[test]
    fn reads_every_number_of_a_running_project() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("kennel-shop.service");
        pretend(&folder, "12\n4194000\n");
        let units = Cgroups::at(root.path()).units().unwrap();
        let inode = std::os::unix::fs::MetadataExt::ino(&fs::metadata(&folder).unwrap());
        assert_eq!(
            units,
            [Unit {
                project: id("shop"),
                cgroup_id: inode,
                frozen: false,
                pids: vec![12, 4_194_000],
                memory: 1230,
                swapped: 4096,
                cpu_usec: 123_456,
            }]
        );
    }

    #[test]
    fn finds_processes_in_folders_below() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("kennel-shop.service");
        pretend(&folder, "");
        pretend(&folder.join("a"), "5\n");
        pretend(&folder.join("a/b"), "6\n7\n");
        let units = Cgroups::at(root.path()).units().unwrap();
        let mut pids = units[0].pids.clone();
        pids.sort_unstable();
        assert_eq!(pids, [5, 6, 7]);
    }

    #[test]
    fn leaves_out_folders_without_processes_and_other_units() {
        let root = tempfile::tempdir().unwrap();
        pretend(&root.path().join("kennel-empty.service"), "");
        pretend(&root.path().join("pup-kennel-watch.service"), "9\n");
        pretend(&root.path().join("kennel-not a project.service"), "9\n");
        fs::create_dir(root.path().join("kennel-half-removed.service")).unwrap();
        fs::write(root.path().join("kennel-file.service"), "").unwrap();
        fs::write(root.path().join("cgroup.procs"), "9\n").unwrap();
        assert_eq!(Cgroups::at(root.path()).units().unwrap(), []);
    }

    #[test]
    fn no_folder_means_nothing_runs() {
        let root = tempfile::tempdir().unwrap();
        let nowhere = Cgroups::at(root.path().join("app-pupkennel.slice"));
        assert_eq!(nowhere.units().unwrap(), []);
        assert_eq!(nowhere.rest(&id("shop")).unwrap(), None);
        assert_eq!(nowhere.pids("kennel-shop.service").unwrap(), [0; 0]);
    }

    #[test]
    fn a_kernel_without_memory_numbers_is_no_problem() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("kennel-shop.service");
        pretend(&folder, "12\n");
        fs::remove_file(folder.join("memory.stat")).unwrap();
        fs::remove_file(folder.join("memory.swap.current")).unwrap();
        let units = Cgroups::at(root.path()).units().unwrap();
        assert_eq!((units[0].memory, units[0].swapped, units[0].cpu_usec), (0, 0, 123_456));
    }

    #[test]
    fn a_project_told_to_sleep_counts_as_asleep_even_before_its_last_process_stopped() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("kennel-shop.service");
        pretend(&folder, "12\n");
        fs::write(folder.join("cgroup.freeze"), "1\n").unwrap();
        let cgroups = Cgroups::at(root.path());
        assert!(cgroups.units().unwrap()[0].frozen);
        assert_eq!(cgroups.rest(&id("shop")).unwrap(), Some(Rest::Between));
        fs::write(folder.join("cgroup.events"), "populated 1\nfrozen 1\n").unwrap();
        assert_eq!(cgroups.rest(&id("shop")).unwrap(), Some(Rest::Asleep));
        fs::write(folder.join("cgroup.freeze"), "0\n").unwrap();
        assert_eq!(cgroups.rest(&id("shop")).unwrap(), Some(Rest::Between));
        fs::write(folder.join("cgroup.events"), "populated 1\nfrozen 0\n").unwrap();
        assert_eq!(cgroups.rest(&id("shop")).unwrap(), Some(Rest::Awake));
    }

    #[test]
    fn projects_that_end_while_we_look_are_left_out() {
        let root = tempfile::tempdir().unwrap();
        pretend(&root.path().join("kennel-stays.service"), "1\n");
        let cgroups = Cgroups::at(root.path());
        std::thread::scope(|scope| {
            let churn = scope.spawn(|| {
                for _ in 0..500 {
                    let folder = root.path().join("kennel-goes.service");
                    pretend(&folder.join("below"), "2\n");
                    fs::remove_dir_all(&folder).unwrap();
                }
            });
            while !churn.is_finished() {
                let units = cgroups.units().unwrap();
                assert!(units.iter().any(|unit| unit.project == id("stays")), "{units:?}");
            }
        });
    }

    #[test]
    fn reads_a_project_with_thousands_of_processes() {
        let root = tempfile::tempdir().unwrap();
        let list = (1..=20_000).map(|pid| format!("{pid}\n")).collect::<Vec<_>>().concat();
        pretend(&root.path().join("kennel-shop.service"), &list);
        assert_eq!(Cgroups::at(root.path()).units().unwrap()[0].pids.len(), 20_000);
    }
}
