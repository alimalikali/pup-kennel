//! Guess how to run a project from the files in its folder.

mod compose;
mod files;
mod name;
mod port;
mod root;
mod scripts;
mod settings;
mod steps;
#[cfg(test)]
mod tests;
mod tools;

pub use name::project_name;
pub use port::port_of;
pub use root::project_root;

use std::path::Path;

use crate::Draft;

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
