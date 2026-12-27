//! Guess how to run a project from the files in its folder.

mod files;
mod name;
mod root;
#[cfg(test)]
mod tests;

pub use name::project_name;
pub use root::project_root;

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

/// The port that a command will listen on, if its options or the folder's files say so.
pub fn port_of(_command: &str, _dir: &Path) -> Option<Port> {
    todo!("detect")
}
