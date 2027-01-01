//! Exit codes, and which problem gets which one. `docs/CLI.md` promises that they never change.

use std::{fmt, process::ExitCode};

use kennel_core::{
    HolderKind,
    engine::{CloseError, FindError, LookError, QuitError, RemoveError, StartError, StopError, WatchError},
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
            Self::NotRunning(_) | Self::CantSleep { .. } => Exit::Failed,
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

impl Problem for QuitError {
    fn exit(&self) -> Exit {
        match self {
            Self::NotOpen(_) => Exit::NotThere,
            Self::StillOpen(_) => Exit::Undecided,
            Self::RunsKennel(_) => Exit::Failed,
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

#[cfg(test)]
mod tests {
    use std::io;

    use kennel_core::{ExitReason, Holder, ProcessKey, testing::port};

    use super::*;

    const ALL: [(Exit, &str); 6] = [
        (Exit::Failed, "It did not work."),
        (Exit::Usage, "Wrong arguments"),
        (Exit::NotThere, "There is no such project, or nothing holds that port"),
        (Exit::NotYours, "The program belongs to the system or to another user"),
        (Exit::Lacking, "This laptop lacks something Kennel needs."),
        (Exit::Undecided, "It needs a decision first"),
    ];

    #[test]
    fn codes_are_those_of_the_manual() {
        let manual = include_str!("../../../docs/CLI.md");
        let table = manual.split("## Exit codes").nth(1).unwrap().split("##").next().unwrap();
        let rows: Vec<(u8, &str)> = table
            .lines()
            .filter_map(|line| line.strip_prefix("| ")?.strip_suffix(" |")?.split_once(" | "))
            .filter_map(|(code, meaning)| Some((code.parse().ok()?, meaning)))
            .collect();
        for (exit, meaning) in ALL {
            let row = rows.iter().find(|(code, _)| *code == exit as u8).unwrap();
            assert!(row.1.starts_with(meaning), "{exit:?}: {row:?}");
        }
        // 0 is no failure, and Linux makes 130 out of Ctrl+C.
        assert_eq!(rows.len(), ALL.len() + 2, "{rows:?}");
    }

    #[test]
    fn every_problem_has_its_code() {
        let app =
            Holder { name: "Discord".into(), kind: HolderKind::App(ProcessKey { pid: 5, start_ticks: 1 }) };
        let system = Holder { name: "SSH".into(), kind: HolderKind::System { stop_command: None } };
        let port = port(3000);
        let refused = || io::Error::from(io::ErrorKind::PermissionDenied);
        let problems: [(Failure, Exit); 13] = [
            (StartError::PortTaken { port, holder: app.clone() }.into(), Exit::Undecided),
            (StartError::PortTaken { port, holder: system }.into(), Exit::NotYours),
            (StartError::AlreadyRunning("Shop".into()).into(), Exit::Failed),
            (
                StartError::Ended { name: "Shop".into(), reason: ExitReason::Code(3), last_lines: vec![] }
                    .into(),
                Exit::Failed,
            ),
            (StartError::Close(CloseError::Free(port)).into(), Exit::NotThere),
            (CloseError::NotADevServer { port, holder: app }.into(), Exit::Undecided),
            (CloseError::NeedsRoot { port, name: "SSH".into(), stop_command: None }.into(), Exit::NotYours),
            (CloseError::Terminate(TerminateError::NotAllowed(7)).into(), Exit::NotYours),
            (StopError::Supervisor(SupervisorError::Unavailable(Box::new(refused()))).into(), Exit::Lacking),
            (FindError::Unknown { typed: "shp".into(), suggestion: None }.into(), Exit::NotThere),
            (FindError::Several { typed: "s".into(), names: vec![] }.into(), Exit::Usage),
            (StoreError::Draft(kennel_core::store::DraftProblem::NoName).into(), Exit::Usage),
            (PathsError::NoRuntimeDir.into(), Exit::Lacking),
        ];
        for (failure, exit) in problems {
            assert_eq!(failure.exit, exit, "{failure}");
        }
    }

    #[test]
    fn several_failures_say_everything_and_the_first_decides() {
        assert!(Failure::all(Vec::new()).is_ok());
        let failure = Failure::all(vec![
            Failure::new(Exit::NotThere, "Nothing is using port 1"),
            Failure::new(Exit::Failed, "It broke").about("Shop").with_next("Try again"),
        ]);
        let failure = failure.unwrap_err();
        assert_eq!(failure.exit, Exit::NotThere);
        assert_eq!(failure.to_string(), "Nothing is using port 1\nShop: It broke. Try again");
    }
}
