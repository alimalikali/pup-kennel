use std::{path::PathBuf, sync::Arc, sync::Mutex, time::Duration};

use crate::{
    Draft, ExitReason, Holder, Port, Project, ProjectId, Stray,
    store::{ProjectStore, StoreError},
    traits::{Clock, Probe, ProbeError, Stop, Supervisor, SupervisorError, TerminateError, Terminator},
};

/// Everything a person can do. The window and the `kennel` command both use it, so they behave the same.
///
/// It is safe to call from several threads. Waiting never blocks other calls.
pub struct Kennel {
    _store: ProjectStore,
    _supervisor: Arc<dyn Supervisor>,
    _terminator: Arc<dyn Terminator>,
    _probe: Mutex<Box<dyn Probe>>,
    _clock: Box<dyn Clock + Sync>,
    _uid: u32,
    _home: PathBuf,
}

/// Choices for [`Kennel::start`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StartOptions {
    /// If another program holds the project's port, stop it first.
    pub take_port: bool,
}

/// A project that runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ready {
    /// It listens on this port.
    On(Port),
    /// It runs, but it has no saved port and does not listen on one.
    WithoutPort,
    /// It still runs, but it does not listen yet, and the time to wait is over.
    StillStarting,
}

/// A project did not start.
#[derive(Debug, thiserror::Error)]
pub enum StartError {
    /// It runs already.
    #[error("\"{0}\" is already running")]
    AlreadyRunning(String),
    /// Its folder is gone.
    #[error("There is no folder at {}. Move it back, or edit the project", .0.display())]
    FolderMissing(PathBuf),
    /// Another program holds its port.
    #[error("Port {port} is taken by {}", holder.name)]
    PortTaken {
        /// The port.
        port: Port,
        /// Who holds it.
        holder: Holder,
    },
    /// The command ended right after the start.
    #[error("\"{name}\" stopped right after the start ({})", crate::words::exit_reason(reason))]
    Ended {
        /// The project's name.
        name: String,
        /// How it ended.
        reason: ExitReason,
        /// The last lines it printed.
        last_lines: Vec<String>,
    },
    /// The port could not be freed.
    #[error(transparent)]
    Close(#[from] CloseError),
    /// systemd could not do it.
    #[error(transparent)]
    Supervisor(#[from] SupervisorError),
    /// The kernel did not answer.
    #[error(transparent)]
    Probe(#[from] ProbeError),
    /// The saved projects could not be read.
    #[error(transparent)]
    Store(#[from] StoreError),
}

/// A project did not stop.
#[derive(Debug, thiserror::Error)]
pub enum StopError {
    /// It does not run.
    #[error("\"{0}\" is not running")]
    NotRunning(String),
    /// It runs outside Kennel and could not be ended.
    #[error(transparent)]
    Terminate(#[from] TerminateError),
    /// systemd could not do it.
    #[error(transparent)]
    Supervisor(#[from] SupervisorError),
    /// The kernel did not answer.
    #[error(transparent)]
    Probe(#[from] ProbeError),
    /// The saved projects could not be read.
    #[error(transparent)]
    Store(#[from] StoreError),
}

/// A port that was closed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Closed {
    /// The port.
    pub port: Port,
    /// Who held it.
    pub holder: Holder,
    /// Other ports that the same command held, so they are closed too.
    pub also_closed: Vec<Port>,
}

/// A port could not be closed.
#[derive(Debug, thiserror::Error)]
pub enum CloseError {
    /// Nobody holds it.
    #[error("Nothing is using port {0}")]
    Free(Port),
    /// The holder is not a dev server, so stopping it may lose work. Ask, then call again with `sure`.
    #[error("Port {port} is used by {}, which is not a dev server", holder.name)]
    NotADevServer {
        /// The port.
        port: Port,
        /// Who holds it.
        holder: Holder,
    },
    /// The holder belongs to the system or to another user.
    #[error("Port {port} is used by {name}, which belongs to the system{}", stop_command.as_ref().map(|command| format!(". To close it, run: {command}")).unwrap_or_default())]
    NeedsRoot {
        /// The port.
        port: Port,
        /// Who holds it.
        name: String,
        /// The exact command to type, if Kennel knows it.
        stop_command: Option<String>,
    },
    /// The holder ended, but the port is taken again, usually because something restarts it.
    #[error("Port {port} was closed, but {} took it again", holder.name)]
    TakenAgain {
        /// The port.
        port: Port,
        /// Who holds it now.
        holder: Holder,
    },
    /// The holder could not be ended.
    #[error(transparent)]
    Terminate(#[from] TerminateError),
    /// systemd could not stop the project that holds it.
    #[error(transparent)]
    Supervisor(#[from] SupervisorError),
    /// The kernel did not answer.
    #[error(transparent)]
    Probe(#[from] ProbeError),
    /// The saved projects could not be read.
    #[error(transparent)]
    Store(#[from] StoreError),
}

/// No single project fits what was typed.
#[derive(Debug, thiserror::Error)]
pub enum FindError {
    /// Nothing fits.
    #[error("There is no project called \"{typed}\"{}", suggestion.as_ref().map(|name| format!(". Did you mean \"{name}\"?")).unwrap_or_default())]
    Unknown {
        /// What was typed.
        typed: String,
        /// A saved name that is close to it.
        suggestion: Option<String>,
    },
    /// More than one fits.
    #[error("\"{typed}\" fits more than one project: {}", names.join(", "))]
    Several {
        /// What was typed.
        typed: String,
        /// The names that fit.
        names: Vec<String>,
    },
    /// The saved projects could not be read.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl Kennel {
    /// How long a process gets to end by itself before it is forced, as in pup-portman.
    pub const GRACE: Duration = Duration::from_secs(2);
    /// How long to wait for a port to become free after its holder ended.
    pub const PORT_RELEASE: Duration = Duration::from_secs(1);

    /// Put the parts together.
    pub fn new(
        store: ProjectStore,
        supervisor: Arc<dyn Supervisor>,
        terminator: Arc<dyn Terminator>,
        probe: Box<dyn Probe>,
        clock: Box<dyn Clock + Sync>,
        uid: u32,
        home: PathBuf,
    ) -> Self {
        Self {
            _store: store,
            _supervisor: supervisor,
            _terminator: terminator,
            _probe: Mutex::new(probe),
            _clock: clock,
            _uid: uid,
            _home: home,
        }
    }

    /// The saved projects.
    pub fn store(&self) -> &ProjectStore {
        &self._store
    }

    /// Find a saved project by what somebody typed: its id, its name in any case, or the beginning of
    /// either when only one project fits.
    pub fn find(&self, _typed: &str) -> Result<Project, FindError> {
        todo!("engine")
    }

    /// Start a project. Returns once its command runs. Use [`Self::wait_until_ready`] to wait for its port.
    ///
    /// A project with automatic sleep also gets the watcher started.
    pub fn start(&self, _id: &ProjectId, _options: StartOptions) -> Result<(), StartError> {
        todo!("engine")
    }

    /// Wait until a started project listens on a port, or runs for three seconds if it has no saved
    /// port. Fails as soon as its command ends.
    pub fn wait_until_ready(&self, _id: &ProjectId, _at_most: Duration) -> Result<Ready, StartError> {
        todo!("engine")
    }

    /// Stop a project and all its helpers, also when it sleeps or was started outside Kennel.
    pub fn stop(&self, _id: &ProjectId, _how: Stop) -> Result<(), StopError> {
        todo!("engine")
    }

    /// Stop a project if it runs, and start it again.
    pub fn restart(&self, _id: &ProjectId) -> Result<(), StartError> {
        todo!("engine")
    }

    /// Put a running project to sleep.
    pub fn sleep(&self, _id: &ProjectId) -> Result<(), StopError> {
        todo!("engine")
    }

    /// Wake a sleeping project. Does nothing when it is awake.
    pub fn wake(&self, _id: &ProjectId) -> Result<(), StopError> {
        todo!("engine")
    }

    /// Free a port, whoever holds it.
    ///
    /// A project that Kennel runs is stopped completely. For anything else the whole command that
    /// somebody typed is stopped, not only the process that holds the port, because `npm run dev`
    /// would otherwise leave its other processes behind. Never touches the shell, terminal, editor or
    /// AI tool that started it.
    ///
    /// Without `sure`, a holder that is not a dev server is left alone and
    /// [`CloseError::NotADevServer`] is returned.
    pub fn close_port(&self, _port: Port, _sure: bool) -> Result<Closed, CloseError> {
        todo!("engine")
    }

    /// Stop a dev server that runs outside Kennel.
    pub fn stop_stray(&self, _stray: &Stray) -> Result<(), StopError> {
        todo!("engine")
    }

    /// Remove a project from the list. Refuses with [`StopError`] text when it still runs.
    pub fn remove(&self, _id: &ProjectId) -> Result<Project, RemoveError> {
        todo!("engine")
    }

    /// Save a new project.
    pub fn add(&self, draft: Draft) -> Result<Project, StoreError> {
        self._store.add(draft)
    }

    /// Change a saved project. The change counts from its next start.
    pub fn update(&self, id: &ProjectId, draft: Draft) -> Result<Project, StoreError> {
        self._store.update(id, draft)
    }

    /// The last lines a project printed.
    pub fn log_tail(&self, id: &ProjectId, lines: usize) -> Result<Vec<String>, SupervisorError> {
        self._supervisor.log_tail(id, lines)
    }

    /// The file with everything a project printed.
    pub fn log_path(&self, id: &ProjectId) -> PathBuf {
        self._supervisor.log_path(id)
    }
}

/// A project was not removed.
#[derive(Debug, thiserror::Error)]
pub enum RemoveError {
    /// It still runs.
    #[error("Stop \"{0}\" first, then remove it")]
    StillRunning(String),
    /// systemd did not answer.
    #[error(transparent)]
    Supervisor(#[from] SupervisorError),
    /// The saved projects could not be changed.
    #[error(transparent)]
    Store(#[from] StoreError),
}
