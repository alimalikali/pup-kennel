//! Moves the memory of sleeping projects to swap, so that others can use it.

use std::{fs, io, thread};

use kennel_core::ProjectId;
use rustix::io::{retry_on_intr, write};

use crate::cgroup::{Cgroups, Rest};

/// Linux is asked for this much at once. In between, we look whether the project still sleeps: one that
/// was just woken needs its memory.
const STEP: u64 = 32 * 1024 * 1024;

/// Give a sleeping project's memory back. Does nothing when it is awake, when it does not fit into
/// `free_swap`, or when Linux is too old for it.
///
/// Moving gigabytes takes seconds, so it goes on in the background.
pub fn give_back(cgroups: &Cgroups, project: &ProjectId, free_swap: u64) -> io::Result<()> {
    let Some(used) = cgroups.memory(project)? else { return Ok(()) };
    if used.only_here > free_swap || cgroups.rest(project)? != Some(Rest::Asleep) {
        return Ok(());
    }
    let Some(reclaim) = cgroups.open_reclaim(project)? else { return Ok(()) };
    let (cgroups, project) = (cgroups.clone(), project.clone());
    let give = move || {
        let mut left = used.all;
        while left > 0 && matches!(cgroups.rest(&project), Ok(Some(Rest::Asleep))) {
            let step = left.min(STEP);
            // Linux says "try again" when it could not free all of it. What is left is in use.
            if retry_on_intr(|| write(&reclaim, format!("{step}\n").as_bytes())).is_err() {
                break;
            }
            left -= step;
        }
    };
    thread::Builder::new().name("memory-to-swap".into()).spawn(give).map(drop)
}

/// How much more fits into swap, in bytes.
pub fn free_swap() -> u64 {
    let facts = fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let kilobytes = facts.lines().find_map(|line| line.strip_prefix("SwapFree:")?.trim().strip_suffix(" kB"));
    kilobytes.and_then(|number| number.parse::<u64>().ok()).unwrap_or(0) * 1024
}

#[cfg(test)]
mod tests {
    use std::{
        path::PathBuf,
        time::{Duration, Instant},
    };

    use super::*;

    const MB: u64 = 1024 * 1024;

    /// A pretend project with 100 MB of its own and 60 MB of files.
    fn desk(frozen: u8) -> (tempfile::TempDir, Cgroups, PathBuf) {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("kennel-shop.service");
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("cgroup.freeze"), format!("{frozen}\n")).unwrap();
        fs::write(folder.join("cgroup.events"), format!("populated 1\nfrozen {frozen}\n")).unwrap();
        fs::write(folder.join("memory.current"), format!("{}\n", 160 * MB)).unwrap();
        let (anon, shmem) = (90 * MB, 10 * MB);
        fs::write(folder.join("memory.stat"), format!("anon {anon}\nfile 62914560\nshmem {shmem}\n"))
            .unwrap();
        fs::write(folder.join("memory.reclaim"), "").unwrap();
        let cgroups = Cgroups::at(root.path());
        (root, cgroups, folder.join("memory.reclaim"))
    }

    /// How much Linux was asked for, once nothing more comes.
    fn asked(reclaim: &PathBuf) -> u64 {
        let start = Instant::now();
        let mut text = String::new();
        while start.elapsed() < Duration::from_secs(5) {
            thread::sleep(Duration::from_millis(50));
            let now = fs::read_to_string(reclaim).unwrap();
            if now == text {
                break;
            }
            text = now;
        }
        text.lines().map(|line| line.parse::<u64>().unwrap()).sum()
    }

    fn id() -> ProjectId {
        "shop".parse().unwrap()
    }

    #[test]
    fn asks_for_everything_that_a_sleeping_project_uses() {
        let (_root, cgroups, reclaim) = desk(1);
        give_back(&cgroups, &id(), 100 * MB).unwrap();
        assert_eq!(asked(&reclaim), 160 * MB);
    }

    #[test]
    fn leaves_the_memory_when_swap_is_too_small() {
        let (_root, cgroups, reclaim) = desk(1);
        give_back(&cgroups, &id(), 100 * MB - 1).unwrap();
        assert_eq!(asked(&reclaim), 0);
    }

    #[test]
    fn leaves_a_project_alone_that_is_awake() {
        let (_root, cgroups, reclaim) = desk(0);
        give_back(&cgroups, &id(), u64::MAX).unwrap();
        assert_eq!(asked(&reclaim), 0);
    }

    #[test]
    fn an_older_linux_or_a_stopped_project_is_no_problem() {
        let (_root, cgroups, reclaim) = desk(1);
        fs::remove_file(&reclaim).unwrap();
        give_back(&cgroups, &id(), u64::MAX).unwrap();
        assert!(!reclaim.exists());
        give_back(&cgroups, &"other".parse().unwrap(), u64::MAX).unwrap();
    }

    #[test]
    fn knows_how_much_swap_is_free() {
        let total = |text: String| {
            let line = text.lines().find(|line| line.starts_with("SwapTotal:")).unwrap().to_owned();
            line.split_whitespace().nth(1).unwrap().parse::<u64>().unwrap() * 1024
        };
        assert!(free_swap() <= total(fs::read_to_string("/proc/meminfo").unwrap()));
    }
}
