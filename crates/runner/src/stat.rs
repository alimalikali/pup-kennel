//! The kernel's line about a process.

use std::fs;

use kennel_core::ProcessKey;

/// The numbers Kennel needs from `/proc/<pid>/stat`.
#[derive(Clone, Copy, Debug)]
pub struct Stat {
    pub key: ProcessKey,
    /// It has ended, and only waits for its parent to notice.
    pub ended: bool,
    pub parent: u32,
    pub session: u32,
}

impl Stat {
    /// `None` when the process is gone.
    pub fn read(pid: u32) -> Option<Self> {
        let line = fs::read(format!("/proc/{pid}/stat")).ok()?;
        // The second field is the name in brackets. It may hold spaces and brackets of its own.
        let behind_name = line.iter().rposition(|byte| *byte == b')')?;
        let mut fields = std::str::from_utf8(line.get(behind_name + 1..)?).ok()?.split_ascii_whitespace();
        let ended = matches!(fields.next()?, "Z" | "X");
        let parent = fields.next()?.parse().ok()?;
        let session = fields.nth(1)?.parse().ok()?;
        let start_ticks = fields.nth(15)?.parse().ok()?;
        Some(Self { key: ProcessKey { pid, start_ticks }, ended, parent, session })
    }

    /// Every process there is.
    pub fn all() -> Vec<Self> {
        let folders = fs::read_dir("/proc").into_iter().flatten().flatten();
        folders.filter_map(|folder| Self::read(folder.file_name().to_str()?.parse().ok()?)).collect()
    }
}
