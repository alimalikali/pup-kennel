//! What the rules need from the outside world.
//!
//! `kennel-probe` and `kennel-runner` implement these for Linux. [`crate::testing`] has fakes.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use crate::{Exit, Port, ProcessDetails, ProcessKey, Project, ProjectId, Snapshot, Unit};

/// Reads processes, ports and laptop numbers.
pub trait Probe: Send {
    /// Read everything again. Rates (processor, disk, network) cover the time since the previous call.
    fn refresh(&mut self) -> Result<(), ProbeError>;

    /// The facts from the last refresh. Empty before the first one.
    fn snapshot(&self) -> &Snapshot;

    /// Command line, folder and origin of one process. `None` once the process is gone.
    ///
    /// Answers are remembered for as long as the process lives.
    fn details(&self, process: ProcessKey) -> Option<Arc<ProcessDetails>>;

    /// How many visitors are connected to each of these ports now. Ports without visitors are 0.
    fn visitors(&self, ports: &[Port]) -> Result<BTreeMap<Port, u32>, ProbeError>;

    /// The same, without what goes on inside these cgroups: a connection with both ends in the same one, such
    /// as from a front end to its own API. Where that can't be told, everybody counts.
    fn visitors_from_outside(
        &self,
        ports: &[Port],
        cgroup_ids: &[u64],
    ) -> Result<BTreeMap<Port, u32>, ProbeError> {
        let _ = cgroup_ids;
        self.visitors(ports)
    }
}

/// The kernel did not answer a question it should answer for every user.
#[derive(Debug, thiserror::Error)]
#[error("Could not read {what} from the kernel: {source}")]
pub struct ProbeError {
    /// What was being read, such as `the list of ports`.
    pub what: &'static str,
    /// The kernel's answer.
    #[source]
    pub source: std::io::Error,
}

/// Runs projects so that they outlive the window, and can start, freeze and end all their processes
/// at once.
pub trait Supervisor: Send + Sync {
    /// Start a project that is not running. Returns once its command runs, which is before it
    /// listens on its port.
    fn start(&self, project: &Project) -> Result<(), SupervisorError>;

    /// End every process of a project and wait until they are gone. Works on a sleeping project.
    fn stop(&self, project: &ProjectId, how: Stop) -> Result<(), SupervisorError>;

    /// Freeze a running project.
    ///
    /// When this returns `Ok`, the service that wakes sleeping projects is running. If that service
    /// can't run, the project is awake again and the call fails, so nothing sleeps unattended.
    fn sleep(&self, project: &ProjectId) -> Result<(), SupervisorError>;

    /// Let a sleeping project continue.
    fn wake(&self, project: &ProjectId) -> Result<(), SupervisorError>;

    /// Make sure the service that wakes and sleeps projects runs. It ends by itself when it has
    /// nothing to do.
    fn ensure_watcher(&self) -> Result<(), SupervisorError>;

    /// Give a sleeping project's memory back to the laptop by moving it to swap. Does nothing when
    /// the kernel or the free swap space does not allow it.
    fn reclaim(&self, project: &ProjectId) -> Result<(), SupervisorError>;

    /// Every project that has processes now. Reads only files, so it is cheap enough for every refresh.
    fn units(&self) -> Result<Vec<Unit>, SupervisorError>;

    /// Projects whose last run ended badly. Asks systemd, so it is too slow for every refresh.
    fn failures(&self) -> Result<Vec<Exit>, SupervisorError>;

    /// The last lines a project printed, oldest first, without colour codes.
    fn log_tail(&self, project: &ProjectId, lines: usize) -> Result<Vec<String>, SupervisorError>;

    /// The file that holds a project's output.
    fn log_path(&self, project: &ProjectId) -> PathBuf;

    /// Cut a project's log when it has grown over 10 MB, also while the project writes to it.
    fn trim_log(&self, project: &ProjectId) -> Result<(), SupervisorError> {
        let _ = project;
        Ok(())
    }

    /// Take programs out of a running project, so that they go on when it sleeps or ends. That is for what the
    /// project opened for a person, such as a browser.
    fn spare(&self, project: &ProjectId, programs: &[ProcessKey]) -> Result<(), SupervisorError> {
        let _ = (project, programs);
        Ok(())
    }

    /// Remove what was kept for a project that is not saved any more, such as its log.
    fn forget(&self, project: &ProjectId) -> Result<(), SupervisorError>;
}

/// How to stop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    /// Ask first, and force what is still there after a few seconds.
    Gently,
    /// Force at once.
    Now,
}

/// The supervisor could not do what was asked.
#[derive(Debug, thiserror::Error)]
pub enum SupervisorError {
    /// systemd's user manager does not answer.
    #[error(
        "systemd is not running for this user, so Kennel can't start or stop projects. Run `kennel doctor` for details"
    )]
    Unavailable(#[source] Box<dyn std::error::Error + Send + Sync>),
    /// The project is running already.
    #[error("\"{0}\" is already running")]
    AlreadyRunning(ProjectId),
    /// The project has no processes.
    #[error("\"{0}\" is not running")]
    NotRunning(ProjectId),
    /// systemd refused.
    #[error("systemd could not {action} \"{project}\": {message}")]
    Refused {
        /// What was asked, as a verb: `start`, `stop`, `freeze`.
        action: &'static str,
        /// The project.
        project: ProjectId,
        /// systemd's answer.
        message: String,
    },
    /// The service that wakes sleeping projects can't run.
    #[error("The service that wakes sleeping projects could not start, so nothing was put to sleep: {0}")]
    NoWatcher(String),
    /// It took too long.
    #[error("\"{project}\" did not {action} within {} seconds", waited.as_secs())]
    TimedOut {
        /// What was asked, as a verb.
        action: &'static str,
        /// The project.
        project: ProjectId,
        /// How long Kennel waited.
        waited: Duration,
    },
    /// A file could not be read or written.
    #[error("Could not use {}: {source}", path.display())]
    File {
        /// The file.
        path: PathBuf,
        /// The reason.
        #[source]
        source: std::io::Error,
    },
}

/// Ends processes that Kennel did not start.
pub trait Terminator: Send + Sync {
    /// Ask these processes to end, and force the ones that are still there after `grace`.
    ///
    /// Processes that are gone already count as ended. A process whose start time no longer matches
    /// its key is never touched.
    fn terminate(&self, targets: &[ProcessKey], grace: Duration) -> Result<(), TerminateError>;

    /// Ask these processes to end, and give them this much time. Forces nobody. Returns whether all of them
    /// have ended.
    fn ask(&self, targets: &[ProcessKey], patience: Duration) -> Result<bool, TerminateError>;
}

/// A process could not be ended.
#[derive(Debug, thiserror::Error)]
pub enum TerminateError {
    /// It belongs to somebody else.
    #[error("Process {0} belongs to another user")]
    NotAllowed(u32),
    /// It is still there, even after being forced. This happens while it waits for a broken disk
    /// or network drive.
    #[error("Process {0} did not end, even when forced")]
    Survived(u32),
    /// The kernel answered with something unexpected.
    #[error("Could not end process {pid}: {source}")]
    Kernel {
        /// The process.
        pid: u32,
        /// The kernel's answer.
        #[source]
        source: std::io::Error,
    },
}

/// Notices that somebody wants to reach a sleeping project.
pub trait VisitSensor: Send {
    /// Start to look after a sleeping project, given its cgroup number.
    ///
    /// It remembers the connections that are open now. A browser may send its next request over one
    /// of them, and that never shows up as a new visitor. A request that waits there already counts too.
    fn attend(&mut self, project: &ProjectId, cgroup_id: u64) -> Result<(), ProbeError>;

    /// Stop looking after a project.
    fn release(&mut self, project: &ProjectId);

    /// The projects somebody tries to reach now.
    ///
    /// A new connection counts. On a connection that was open before, only a burst of data the size
    /// of a request counts: open pages send small live-reload pings, and those must not wake anything.
    fn visited(&mut self) -> Result<Vec<ProjectId>, ProbeError>;
}

/// What the folders of the laptop say, so that rules don't read files themselves.
///
/// [`crate::engine`] answers from [`crate::detect`] and remembers the answers for a while.
pub trait Folders {
    /// The project folder that `dir` belongs to, see [`crate::detect::project_root`].
    fn root_of(&self, dir: &Path) -> Option<PathBuf>;
    /// A name for the project in this folder, see [`crate::detect::project_name`].
    fn name_of(&self, root: &Path) -> String;
    /// Whether the folder exists.
    fn exists(&self, dir: &Path) -> bool;
}

/// Time, so that tests don't have to wait.
pub trait Clock: Send {
    /// Time since some fixed moment.
    fn now(&self) -> Duration;
    /// Wait.
    fn pause(&self, time: Duration);
}

/// The real clock.
#[derive(Clone, Copy, Debug)]
pub struct SystemClock {
    start: std::time::Instant,
}

impl Default for SystemClock {
    fn default() -> Self {
        Self { start: std::time::Instant::now() }
    }
}

impl Clock for SystemClock {
    fn now(&self) -> Duration {
        self.start.elapsed()
    }

    fn pause(&self, time: Duration) {
        std::thread::sleep(time);
    }
}
