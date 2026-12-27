//! Exit codes, and which problem gets which one. `docs/CLI.md` promises that they never change.

use std::{fmt, process::ExitCode};

use kennel_core::{
    engine::LookError,
    paths::PathsError,
    store::StoreError,
    traits::{ProbeError, SupervisorError},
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
    /// This laptop lacks something Kennel needs.
    Lacking = 5,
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
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

/// Problems that know their own exit code.
macro_rules! failure_from {
    ($($error:ty => |$problem:pat_param| $exit:expr),+ $(,)?) => {$(
        impl From<$error> for Failure {
            fn from(problem: $error) -> Self {
                let $problem = &problem;
                Self::new($exit, &problem)
            }
        }
    )+};
}

failure_from! {
    PathsError => |_| Exit::Lacking,
    ProbeError => |_| Exit::Failed,
    SupervisorError => |problem| match problem {
        SupervisorError::Unavailable(_) => Exit::Lacking,
        _ => Exit::Failed,
    },
    StoreError => |problem| match problem {
        StoreError::Draft(_) => Exit::Usage,
        StoreError::Unknown(_) => Exit::NotThere,
        _ => Exit::Failed,
    },
}

impl From<LookError> for Failure {
    fn from(problem: LookError) -> Self {
        match problem {
            LookError::Probe(problem) => problem.into(),
            LookError::Supervisor(problem) => problem.into(),
            LookError::Store(problem) => problem.into(),
        }
    }
}
