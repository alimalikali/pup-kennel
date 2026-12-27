use std::{path::PathBuf, time::SystemTime};

use super::{Agent, ExitReason, Machine, Port, ProcessKey, Project, ProjectId};

/// What the window and `kennel list` show: one consistent picture of the laptop.
#[derive(Clone, Debug, PartialEq)]
pub struct Overview {
    /// When the facts were read.
    pub taken_at: SystemTime,
    /// The one sentence that says what matters now.
    pub headline: Headline,
    /// The laptop as a whole.
    pub machine: Machine,
    /// Saved projects, in the order they were saved.
    pub projects: Vec<ProjectView>,
    /// Dev servers that run outside Kennel. The ones left running come first, then the newest.
    pub strays: Vec<Stray>,
    /// Every port in use, lowest first, one entry per port and holder.
    pub ports: Vec<PortRow>,
    /// Who uses the memory and the processor, biggest memory first.
    pub groups: Vec<AppGroup>,
}

/// One sentence about the state of the laptop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Headline {
    /// How worried the sentence is.
    pub mood: Mood,
    /// What it is about.
    pub topic: Topic,
    /// The sentence.
    pub text: String,
}

/// How worried a [`Headline`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Mood {
    /// Nothing needs attention.
    Calm,
    /// Something is worth a look.
    Watch,
    /// The laptop struggles now.
    Strained,
}

/// What a [`Headline`] is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Topic {
    /// Main memory.
    Memory,
    /// The processor.
    Processor,
    /// The temperature.
    Heat,
    /// Free space on the disk.
    Disk,
    /// The battery.
    Battery,
    /// Dev servers that were left running.
    LeftRunning,
}

/// A saved project and what it is doing.
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectView {
    /// The saved project.
    pub project: Project,
    /// What it is doing.
    pub state: ProjectState,
    /// Ports it listens on now, the main one first. A sleeping project keeps its ports.
    pub ports: Vec<Port>,
    /// When it was started. `None` while it is off.
    pub since: Option<SystemTime>,
    /// Processor use in percent of one core.
    pub cpu: f32,
    /// Memory in RAM, in bytes.
    pub memory: u64,
    /// Memory in swap, in bytes.
    pub swapped: u64,
    /// While it is off: who else holds its saved port, so that starting needs a decision first.
    pub port_taken_by: Option<Holder>,
}

/// What a saved project is doing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProjectState {
    /// Not running.
    Off,
    /// Started, but it does not listen on a port yet.
    Starting,
    /// Running.
    Awake,
    /// Frozen: no processor time, and it wakes on a visit.
    Asleep,
    /// Running, but started outside Kennel, for example in a terminal. It can be stopped, not slept.
    Elsewhere(Origin),
    /// Not running, because the last run ended badly.
    Failed(ExitReason),
    /// Not running, and its folder is gone.
    FolderMissing,
}

/// A dev server that runs outside Kennel.
#[derive(Clone, Debug, PartialEq)]
pub struct Stray {
    /// The top process of the command somebody typed, such as `npm run dev`.
    pub key: ProcessKey,
    /// A name for it, from `package.json` or the folder.
    pub name: String,
    /// The project folder.
    pub dir: PathBuf,
    /// The command that starts it again, such as `npm run dev`.
    pub command: String,
    /// Ports it listens on, the main one first. Never empty.
    pub ports: Vec<Port>,
    /// Who started it.
    pub origin: Origin,
    /// When it started.
    pub since: SystemTime,
    /// Whether it was left running: whoever started it is gone, and nobody is connected to it.
    pub left_running: bool,
    /// Processor use of all its processes, in percent of one core.
    pub cpu: f32,
    /// Memory of all its processes, in bytes.
    pub memory: u64,
    /// Every process that stopping it ends.
    pub processes: Vec<ProcessKey>,
    /// The saved project it belongs to, if its folder and its port or command match one. That
    /// project's state is then [`ProjectState::Elsewhere`], and lists show the project instead.
    pub saved_as: Option<ProjectId>,
}

/// Who started a process that Kennel did not start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    /// An AI coding tool.
    Agent(Agent),
    /// A terminal window that is still open.
    Terminal,
    /// An editor or another app that is still open, by its name.
    App(String),
    /// Its terminal is gone, or nothing says where it came from.
    Unknown,
}

/// A port in use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PortRow {
    /// The port.
    pub port: Port,
    /// Who can reach it.
    pub reach: Reach,
    /// Who holds it.
    pub holder: Holder,
    /// A name saved for this port in pup-portman.
    pub label: Option<String>,
}

/// Who can reach a port.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Reach {
    /// Only programs on this laptop.
    ThisLaptop,
    /// Everybody on the same network, unless a firewall stops them.
    Network,
}

/// Who holds a port.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Holder {
    /// A name for people, such as `Ledgerly`, `PostgreSQL` or `VS Code`.
    pub name: String,
    /// What kind of holder it is, which decides how the port can be closed.
    pub kind: HolderKind,
}

/// What kind of program holds a port.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HolderKind {
    /// A project that Kennel runs.
    Project(ProjectId),
    /// A dev server outside Kennel, by the key of its [`Stray`].
    Stray(ProcessKey),
    /// Another program of the same user.
    App(ProcessKey),
    /// A program of another user or of the system. Kennel never asks for root, so it shows the
    /// command that closes the port instead.
    System {
        /// The exact command to type, such as `sudo systemctl stop postgresql`. `None` when Kennel
        /// can't tell which command would do it.
        stop_command: Option<String>,
    },
}

/// Processes that belong together, such as all of Chrome.
#[derive(Clone, Debug, PartialEq)]
pub struct AppGroup {
    /// What the group is.
    pub kind: GroupKind,
    /// A name for people.
    pub name: String,
    /// Memory of all its processes, in bytes.
    pub memory: u64,
    /// Processor use of all its processes, in percent of one core.
    pub cpu: f32,
    /// How many processes it has.
    pub processes: usize,
}

/// What an [`AppGroup`] is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GroupKind {
    /// A project that Kennel runs.
    Project(ProjectId),
    /// A dev server outside Kennel.
    Stray(ProcessKey),
    /// An app of the user.
    App,
    /// Linux itself and its services.
    System,
}
