//! What can come out of the things that [`super::Kennel`] does.

use std::path::PathBuf;

use crate::{
    ExitReason, Holder, Port,
    engine::LookError,
    store::StoreError,
    traits::{ProbeError, SupervisorError, TerminateError},
};

/// Choices for [`super::Kennel::start`].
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

/// A project did not stop, fall asleep or wake up.
#[derive(Debug, thiserror::Error)]
pub enum StopError {
    /// It does not run.
    #[error("\"{0}\" is not running")]
    NotRunning(String),
    /// It runs in a way that does not let it sleep.
    #[error("\"{name}\" can't sleep, because {why}")]
    CantSleep {
        /// The project's name.
        name: String,
        /// The rest of the sentence.
        why: &'static str,
    },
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

/// An app did not quit.
#[derive(Debug, thiserror::Error)]
pub enum QuitError {
    /// It is not open.
    #[error("{0} is not open any more")]
    NotOpen(String),
    /// It was asked and is still there. It may ask about unsaved work.
    #[error("{0} is still open. It may be asking about unsaved work, so look at its window first")]
    StillOpen(String),
    /// Kennel would end with it.
    #[error("Pup Kennel itself runs inside {0}, so it can't quit it")]
    RunsKennel(String),
    /// It could not be ended.
    #[error(transparent)]
    Terminate(#[from] TerminateError),
    /// systemd did not answer.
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

macro_rules! from_look_error {
    ($($error:ty),+) => {$(
        impl From<LookError> for $error {
            fn from(problem: LookError) -> Self {
                match problem {
                    LookError::Probe(problem) => problem.into(),
                    LookError::Supervisor(problem) => problem.into(),
                    LookError::Store(problem) => problem.into(),
                }
            }
        }
    )+};
}

from_look_error!(StartError, StopError, CloseError, QuitError);
