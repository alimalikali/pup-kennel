//! Saved projects in one small text file that people may also edit by hand.

pub(crate) mod disk;
mod draft;
mod format;
#[cfg(test)]
mod tests;

use std::{
    collections::{BTreeMap, btree_map::Entry},
    fs,
    io::{self, ErrorKind},
    os::unix::fs::MetadataExt,
    path::PathBuf,
    time::Duration,
};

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
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    /// Keep an icon in the panel when the window is closed.
    pub tray_icon: bool,
    /// Tell about heat, full memory, a full disk and a low battery while nobody looks at the window.
    pub warnings: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { tray_icon: false, warnings: true }
    }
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
        match fs::read(&self.path) {
            Ok(bytes) => format::read(&self.path, &bytes),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Saved::default()),
            Err(source) => Err(self.unusable(source)),
        }
    }

    /// Read the file only if it changed since `seen` (its change time and size).
    ///
    /// The window calls this every second, so an unchanged file must cost no more than one `stat`.
    /// A file that can't be used is read again by every call, until it is repaired.
    pub fn load_if_changed(&self, seen: &mut Option<Fingerprint>) -> Result<Option<Saved>, StoreError> {
        // Looked up before reading: a change in between is then found by the next call.
        let now = match fs::metadata(&self.path) {
            Ok(file) => Fingerprint { changed: file.modified().ok(), size: file.len(), inode: file.ino() },
            Err(error) if error.kind() == ErrorKind::NotFound => Fingerprint::MISSING,
            Err(source) => return Err(self.unusable(source)),
        };
        if *seen == Some(now) {
            return Ok(None);
        }
        let saved = self.load()?;
        *seen = Some(now);
        Ok(Some(saved))
    }

    /// Save a new project. Its id comes from the name, with a number behind it if it is taken.
    pub fn add(&self, draft: Draft) -> Result<Project, StoreError> {
        self.change(|saved| {
            let draft = draft::check(draft, saved.projects.iter(), None)?;
            let wanted = ProjectId::from_name(&draft.name);
            let mut id = wanted.clone();
            let mut number = 1;
            while saved.projects.iter().any(|project| project.id == id) {
                number += 1;
                id = wanted.numbered(number);
            }
            let project = with_id(id, draft);
            saved.projects.push(project.clone());
            Ok(project)
        })
    }

    /// Change a saved project. The id stays the same.
    pub fn update(&self, id: &ProjectId, draft: Draft) -> Result<Project, StoreError> {
        self.change(|saved| {
            let place = saved.place_of(id)?;
            let old = saved.projects.remove(place);
            let draft = draft::check(draft, saved.projects.iter(), Some(&old.dir))?;
            let project = with_id(old.id, draft);
            saved.projects.insert(place, project.clone());
            Ok(project)
        })
    }

    /// Remove a saved project and return it. The folder on disk is never touched.
    pub fn remove(&self, id: &ProjectId) -> Result<Project, StoreError> {
        self.change(|saved| {
            let place = saved.place_of(id)?;
            Ok(saved.projects.remove(place))
        })
    }

    /// Change the settings.
    pub fn set_settings(&self, settings: Settings) -> Result<(), StoreError> {
        self.change(|saved| {
            saved.settings = settings;
            Ok(())
        })
    }

    /// Add names for ports. Names that are saved already stay as they are. Returns how many are new.
    pub fn add_port_names(&self, names: &BTreeMap<Port, String>) -> Result<usize, StoreError> {
        self.change(|saved| {
            let before = saved.port_names.len();
            for (port, name) in names {
                if let Entry::Vacant(free) = saved.port_names.entry(*port) {
                    free.insert(name.clone());
                }
            }
            Ok(saved.port_names.len() - before)
        })
    }

    /// Change what the file holds now, not what this program read earlier. When `change` fails, or
    /// leaves everything as it was, the file is not written.
    fn change<T>(&self, change: impl FnOnce(&mut Saved) -> Result<T, StoreError>) -> Result<T, StoreError> {
        let _lock = disk::lock(&self.path, Self::LOCK_WAIT)?;
        let before = self.load()?;
        let mut saved = before.clone();
        let answer = change(&mut saved)?;
        if saved != before {
            let text = format::write(&saved).map_err(|error| self.unusable(io::Error::other(error)))?;
            disk::replace(&self.path, &text)?;
        }
        Ok(answer)
    }

    fn unusable(&self, source: io::Error) -> StoreError {
        StoreError::File { path: self.path.clone(), source }
    }
}

impl Saved {
    fn place_of(&self, id: &ProjectId) -> Result<usize, StoreError> {
        let place = self.projects.iter().position(|project| project.id == *id);
        place.ok_or_else(|| StoreError::Unknown(id.clone()))
    }
}

fn with_id(id: ProjectId, draft: Draft) -> Project {
    let Draft { name, dir, command, port, auto_sleep_minutes } = draft;
    Project { id, name, dir, command, port, auto_sleep_minutes }
}

/// Tells whether the file changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fingerprint {
    pub(crate) changed: Option<std::time::SystemTime>,
    pub(crate) size: u64,
    pub(crate) inode: u64,
}

impl Fingerprint {
    const MISSING: Self = Self { changed: None, size: 0, inode: 0 };
}
