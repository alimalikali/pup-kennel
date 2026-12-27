//! Exit codes, and which problem gets which one. `docs/CLI.md` promises that they never change.

use std::{fmt, process::ExitCode};

use kennel_core::{
    HolderKind,
    engine::{CloseError, FindError, LookError, RemoveError, StartError, StopError, WatchError},
    import::ImportError,
    paths::PathsError,
    store::StoreError,
    traits::{ProbeError, SupervisorError, TerminateError},
};

/// How a command ended when it did not work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Exit {
    /// It did not work.
    Failed = 1,
    /// Wrong arguments.
    Usage = 2,
    /// There is no such project, or nothing holds that port.
    NotThere = 3,
    /// The program belongs to the system or to another user.
    NotYours = 4,
    /// This laptop lacks something Kennel needs.
    Lacking = 5,
    /// It needs a decision first.
    Undecided = 6,
}

impl From<Exit> for ExitCode {
    fn from(exit: Exit) -> Self {
        Self::from(exit as u8)
    }
}

/// Why a command did not work, in words for the person who typed it.
#[derive(Debug)]
pub struct Failure {
    pub exit: Exit,
    message: String,
}

impl Failure {
    pub fn new(exit: Exit, message: impl fmt::Display) -> Self {
        Self { exit, message: message.to_string() }
    }

    /// Say what it is about, when a command does several things.
    pub fn about(self, name: &str) -> Self {
        Self { message: format!("{name}: {self}"), ..self }
    }

    /// Say what to do next. Every message is a sentence without its full stop.
    pub fn with_next(self, step: impl fmt::Display) -> Self {
        Self { message: format!("{self}. {step}"), ..self }
    }

    /// One failure for all of them. The first one decides the exit code.
    pub fn all(failures: Vec<Self>) -> Result<(), Self> {
        let Some(exit) = failures.first().map(|failure| failure.exit) else { return Ok(()) };
        let messages: Vec<String> = failures.into_iter().map(|failure| failure.message).collect();
        Err(Self { exit, message: messages.join("\n") })
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

/// Something that can go wrong. Its text is already meant for people, so only the code is missing.
pub trait Problem: fmt::Display {
    fn exit(&self) -> Exit;
}

impl<P: Problem> From<P> for Failure {
    fn from(problem: P) -> Self {
        Self::new(problem.exit(), problem)
    }
}

impl Problem for PathsError {
    fn exit(&self) -> Exit {
        Exit::Lacking
    }
}

impl Problem for ProbeError {
    fn exit(&self) -> Exit {
        Exit::Failed
    }
}

impl Problem for ImportError {
    fn exit(&self) -> Exit {
        Exit::Failed
    }
}

impl Problem for SupervisorError {
    fn exit(&self) -> Exit {
        if matches!(self, Self::Unavailable(_)) { Exit::Lacking } else { Exit::Failed }
    }
}

impl Problem for TerminateError {
    fn exit(&self) -> Exit {
        if matches!(self, Self::NotAllowed(_)) { Exit::NotYours } else { Exit::Failed }
    }
}

impl Problem for StoreError {
    fn exit(&self) -> Exit {
        match self {
            Self::Draft(_) => Exit::Usage,
            Self::Unknown(_) => Exit::NotThere,
            _ => Exit::Failed,
        }
    }
}

impl Problem for FindError {
    fn exit(&self) -> Exit {
        match self {
            Self::Unknown { .. } => Exit::NotThere,
            Self::Several { .. } => Exit::Usage,
            Self::Store(problem) => problem.exit(),
        }
    }
}

impl Problem for LookError {
    fn exit(&self) -> Exit {
        match self {
            Self::Probe(problem) => problem.exit(),
            Self::Supervisor(problem) => problem.exit(),
            Self::Store(problem) => problem.exit(),
        }
    }
}

impl Problem for StartError {
    fn exit(&self) -> Exit {
        match self {
            // Nobody but root can free such a port, so there is nothing to decide.
            Self::PortTaken { holder, .. } if matches!(holder.kind, HolderKind::System { .. }) => {
                Exit::NotYours
            }
            Self::PortTaken { .. } => Exit::Undecided,
            Self::AlreadyRunning(_) | Self::FolderMissing(_) | Self::Ended { .. } => Exit::Failed,
            Self::Close(problem) => problem.exit(),
            Self::Supervisor(problem) => problem.exit(),
            Self::Probe(problem) => problem.exit(),
            Self::Store(problem) => problem.exit(),
        }
    }
}

impl Problem for StopError {
    fn exit(&self) -> Exit {
        match self {
            Self::NotRunning(_) => Exit::Failed,
            Self::Terminate(problem) => problem.exit(),
            Self::Supervisor(problem) => problem.exit(),
            Self::Probe(problem) => problem.exit(),
            Self::Store(problem) => problem.exit(),
        }
    }
}

impl Problem for CloseError {
    fn exit(&self) -> Exit {
        match self {
            Self::Free(_) => Exit::NotThere,
            Self::NotADevServer { .. } => Exit::Undecided,
            Self::NeedsRoot { .. } => Exit::NotYours,
            Self::TakenAgain { .. } => Exit::Failed,
            Self::Terminate(problem) => problem.exit(),
            Self::Supervisor(problem) => problem.exit(),
            Self::Probe(problem) => problem.exit(),
            Self::Store(problem) => problem.exit(),
        }
    }
}

impl Problem for RemoveError {
    fn exit(&self) -> Exit {
        match self {
            Self::StillRunning(_) => Exit::Failed,
            Self::Supervisor(problem) => problem.exit(),
            Self::Store(problem) => problem.exit(),
        }
    }
}

impl Problem for WatchError {
    fn exit(&self) -> Exit {
        match self {
            Self::Probe(problem) => problem.exit(),
            Self::Supervisor(problem) => problem.exit(),
        }
    }
}
