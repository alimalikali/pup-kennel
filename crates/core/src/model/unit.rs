use super::ProjectId;

/// A project that Kennel started and that still has processes, as the cgroup tree shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unit {
    /// Whose it is.
    pub project: ProjectId,
    /// Inode of the project's cgroup folder. Listeners carry the same number.
    pub cgroup_id: u64,
    /// Whether it sleeps.
    pub frozen: bool,
    /// Process numbers, including every helper the project started.
    pub pids: Vec<u32>,
    /// Memory in RAM, in bytes, without the file cache.
    pub memory: u64,
    /// Memory moved to swap, in bytes.
    pub swapped: u64,
    /// Processor time used so far, in microseconds.
    pub cpu_usec: u64,
}

/// How a project's last run ended, when it did not end well.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Exit {
    /// Whose run it was.
    pub project: ProjectId,
    /// Why it ended.
    pub reason: ExitReason,
}

/// Why a run ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExitReason {
    /// The command returned this exit code.
    Code(i32),
    /// The command was ended by this signal number.
    Signal(i32),
    /// Linux ended it because memory ran out.
    OutOfMemory,
    /// systemd could not start it, or ended it for a reason of its own.
    Other(String),
}
