//! Guess how to run a project from the files in its folder.

use std::path::Path;

use crate::{Draft, Port};

/// What a folder says about itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Suggestion {
    /// A complete draft with the best guess. The command is empty when there is no guess.
    pub draft: Draft,
    /// Other commands the folder offers, best first, such as the other scripts in `package.json`.
    pub other_commands: Vec<String>,
}

/// Look at a folder that somebody wants to add.
///
/// It reads a few small files and never runs anything.
pub fn suggest(_dir: &Path) -> Suggestion {
    todo!("detect")
}

/// The project folder that `dir` belongs to: the nearest folder at or above it that looks like the
/// root of a project, but never `home` itself or anything above it. `None` when there is none.
pub fn project_root(_dir: &Path, _home: &Path) -> Option<std::path::PathBuf> {
    todo!("detect")
}

/// A name for the project in this folder: the one in `package.json`, `Cargo.toml` or
/// `pyproject.toml`, or else the folder's own name.
pub fn project_name(_dir: &Path) -> String {
    todo!("detect")
}

/// The port that a command will listen on, if its options or the folder's files say so.
pub fn port_of(_command: &str, _dir: &Path) -> Option<Port> {
    todo!("detect")
}
