//! Saved projects in one small text file that people may also edit by hand.

use std::{collections::BTreeMap, path::PathBuf, time::Duration};

use crate::{Draft, Port, Project, ProjectId};

/// The file with the saved projects, `~/.config/pup-kennel/projects.toml`.
///
/// Every change reads the file again under a lock and replaces it in one step, so the window and the
/// `kennel` command can work at the same time and a crash never leaves half a file.
#[derive(Clone, Debug)]
pub struct ProjectStore {
    path: PathBuf,
}

/// What the file holds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Saved {
    /// The projects, in the order they were added.
    pub projects: Vec<Project>,
    /// Names for ports without a project, imported from pup-portman.
    pub port_names: BTreeMap<Port, String>,
    /// Choices made in the window.
    pub settings: Settings,
}

/// Choices made in the window.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Keep an icon in the panel when the window is closed.
    pub tray_icon: bool,
}

/// The saved projects could not be read or changed.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// The file has a mistake in it. Kennel never overwrites such a file.
    #[error("{} has a mistake in it, so nothing was changed: {message}", path.display())]
    Broken {
        /// The file.
        path: PathBuf,
        /// What is wrong, with the line number.
        message: String,
    },
    /// The file was written by a newer version.
    #[error("{} was written by a newer version of Pup Kennel. Update the app to use it", .0.display())]
    TooNew(PathBuf),
    /// Another program holds the lock.
    #[error("Another program is changing the saved projects. Try again in a moment")]
    Busy,
    /// Reading or writing failed.
    #[error("Could not use {}: {source}", path.display())]
    File {
        /// The file.
        path: PathBuf,
        /// The reason.
        #[source]
        source: std::io::Error,
    },
    /// The draft can't be saved as it is.
    #[error(transparent)]
    Draft(#[from] DraftProblem),
    /// No project has this id.
    #[error("There is no saved project \"{0}\"")]
    Unknown(ProjectId),
}

/// Why a draft can't be saved.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum DraftProblem {
    /// The name is empty.
    #[error("Give the project a name")]
    NoName,
    /// The name is too long.
    #[error("Keep the name under {} characters", Draft::MAX_NAME)]
    LongName,
    /// Another project has the same name.
    #[error("There is already a project called \"{0}\"")]
    NameTaken(String),
    /// The command is empty.
    #[error("Add the command that starts the project, such as npm run dev")]
    NoCommand,
    /// The command has a line break or another control character in it.
    #[error("Keep the command on one line")]
    BrokenCommand,
    /// The command puts itself in the background, so Kennel could not see or stop it.
    #[error("Leave out the & at the end. Kennel already runs the project in the background")]
    Background,
    /// The command starts containers and leaves at once, so Kennel could not see or stop them.
    #[error("Leave out {0}, so Kennel can see when the containers stop")]
    Detached(String),
    /// The folder is not an absolute path to an existing folder.
    #[error("There is no folder at {}", .0.display())]
    NoFolder(PathBuf),
}

impl Draft {
    /// Longest name, in characters.
    pub const MAX_NAME: usize = 60;
}

impl ProjectStore {
    /// How long a change waits for the lock.
    pub const LOCK_WAIT: Duration = Duration::from_secs(2);

    /// Use this file. It does not have to exist yet.
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// The file.
    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    /// Read the file. A missing file means nothing is saved yet.
    pub fn load(&self) -> Result<Saved, StoreError> {
        todo!("store")
    }

    /// Read the file only if it changed since `seen` (its change time and size).
    ///
    /// The window calls this every second, so an unchanged file must cost no more than one `stat`.
    pub fn load_if_changed(&self, _seen: &mut Option<Fingerprint>) -> Result<Option<Saved>, StoreError> {
        todo!("store")
    }

    /// Save a new project. Its id comes from the name, with a number behind it if it is taken.
    pub fn add(&self, _draft: Draft) -> Result<Project, StoreError> {
        todo!("store")
    }

    /// Change a saved project. The id stays the same.
    pub fn update(&self, _id: &ProjectId, _draft: Draft) -> Result<Project, StoreError> {
        todo!("store")
    }

    /// Remove a saved project and return it. The folder on disk is never touched.
    pub fn remove(&self, _id: &ProjectId) -> Result<Project, StoreError> {
        todo!("store")
    }

    /// Change the settings.
    pub fn set_settings(&self, _settings: Settings) -> Result<(), StoreError> {
        todo!("store")
    }

    /// Add names for ports. Names that are saved already stay as they are. Returns how many are new.
    pub fn add_port_names(&self, _names: &BTreeMap<Port, String>) -> Result<usize, StoreError> {
        todo!("store")
    }
}

/// Tells whether the file changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fingerprint {
    pub(crate) changed: Option<std::time::SystemTime>,
    pub(crate) size: u64,
    pub(crate) inode: u64,
}
