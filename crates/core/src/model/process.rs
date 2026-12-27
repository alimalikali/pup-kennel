use std::{fmt, path::PathBuf, sync::Arc, time::SystemTime};

/// One process, safe against the kernel reusing its number.
///
/// Linux gives a freed pid to a new process sooner or later. The start time tells the two apart, so
/// anything that stops a process must compare both.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProcessKey {
    /// Process number.
    pub pid: u32,
    /// Start time in clock ticks since boot (field 22 of `/proc/<pid>/stat`).
    pub start_ticks: u64,
}

/// What the process table says about one process.
#[derive(Clone, Debug, PartialEq)]
pub struct Process {
    /// Identity.
    pub key: ProcessKey,
    /// Parent process number. 0 for the first processes of the system.
    pub parent: u32,
    /// Process group. A shell puts each command it starts in a group of its own.
    pub group: u32,
    /// Session. A terminal window usually has one.
    pub session: u32,
    /// Whether the process still has a controlling terminal.
    pub has_terminal: bool,
    /// Owner.
    pub uid: u32,
    /// Short name from the kernel, at most 15 bytes.
    pub name: Arc<str>,
    /// When the process started.
    pub started_at: SystemTime,
    /// Processor time since the previous refresh, in percent of one core. 250 means two and a half
    /// cores. 0 on the first refresh.
    pub cpu: f32,
    /// Memory in RAM, in bytes, including pages shared with other processes.
    pub resident: u64,
    /// The part of `resident` that other processes may share, in bytes.
    pub shared: u64,
}

impl Process {
    /// Memory that would come back if only this process ended. Adding this up over many processes
    /// does not count shared pages twice.
    pub const fn private_memory(&self) -> u64 {
        self.resident.saturating_sub(self.shared)
    }
}

/// Facts that cost more to read, so they are read only for the few processes that need them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProcessDetails {
    /// The command line, one entry per argument. Empty for kernel threads.
    pub args: Vec<String>,
    /// The program file. `None` when the kernel does not let us read it.
    pub exe: Option<PathBuf>,
    /// The working folder. `None` when the kernel does not let us read it.
    pub cwd: Option<PathBuf>,
    /// The AI coding tool that started this process, if it left its mark.
    pub agent: Option<Agent>,
}

/// AI coding tools that mark the processes they start with an environment variable.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Agent {
    /// Anthropic Claude Code.
    ClaudeCode,
    /// OpenAI Codex.
    Codex,
    /// Cursor's agent.
    Cursor,
    /// Google Gemini CLI.
    GeminiCli,
    /// A tool that sets the shared `AI_AGENT` mark but is not in this list.
    Other,
}

impl fmt::Display for Agent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::ClaudeCode => "Claude Code",
            Self::Codex => "Codex",
            Self::Cursor => "Cursor",
            Self::GeminiCli => "Gemini CLI",
            Self::Other => "an AI agent",
        })
    }
}
