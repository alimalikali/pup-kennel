//! Where Kennel keeps its files.

use std::{env, path::PathBuf};

/// Every file and folder Kennel uses. All of them belong to the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paths {
    /// Saved projects: `~/.config/pup-kennel/projects.toml`.
    pub store: PathBuf,
    /// One log file per project: `~/.local/state/pup-kennel/logs/`.
    pub logs: PathBuf,
    /// Files that may disappear at logout: `/run/user/<uid>/pup-kennel/`.
    pub runtime: PathBuf,
    /// Names saved by pup-portman: `~/.config/pup-portman/projects.json` or its older place.
    pub portman: Vec<PathBuf>,
    /// The user's home folder.
    pub home: PathBuf,
}

/// The session has no home folder or no runtime folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PathsError {
    /// `HOME` is not set.
    #[error("HOME is not set, so Kennel does not know where to save projects")]
    NoHome,
    /// `XDG_RUNTIME_DIR` is not set.
    #[error("XDG_RUNTIME_DIR is not set. Start Kennel from a normal login session")]
    NoRuntimeDir,
}

impl Paths {
    /// Read the places from the environment, following the XDG base directory rules.
    pub fn from_env() -> Result<Self, PathsError> {
        Self::resolve(|name| env::var_os(name).map(PathBuf::from))
    }

    /// The same with any source of variables, for tests.
    pub fn resolve(variable: impl Fn(&str) -> Option<PathBuf>) -> Result<Self, PathsError> {
        // The XDG rules say that a relative path must be ignored.
        let folder = |name: &str| variable(name).filter(|path| path.is_absolute());
        let home = folder("HOME").ok_or(PathsError::NoHome)?;
        let config = folder("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config"));
        let state = folder("XDG_STATE_HOME").unwrap_or_else(|| home.join(".local/state"));
        let runtime = folder("XDG_RUNTIME_DIR").ok_or(PathsError::NoRuntimeDir)?;
        let portman = match folder("PUP_PORTMAN_HOME") {
            Some(custom) => vec![custom.join("projects.json")],
            None => vec![config.join("pup-portman/projects.json"), home.join(".pup-portman/projects.json")],
        };
        Ok(Self {
            store: config.join("pup-kennel/projects.toml"),
            logs: state.join("pup-kennel/logs"),
            runtime: runtime.join("pup-kennel"),
            portman,
            home,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolve(variables: &[(&str, &str)]) -> Result<Paths, PathsError> {
        Paths::resolve(|name| variables.iter().find(|(key, _)| *key == name).map(|(_, value)| value.into()))
    }

    #[test]
    fn uses_the_usual_places() {
        let paths = resolve(&[("HOME", "/home/a"), ("XDG_RUNTIME_DIR", "/run/user/1000")]).unwrap();
        assert_eq!(paths.store, PathBuf::from("/home/a/.config/pup-kennel/projects.toml"));
        assert_eq!(paths.logs, PathBuf::from("/home/a/.local/state/pup-kennel/logs"));
        assert_eq!(paths.runtime, PathBuf::from("/run/user/1000/pup-kennel"));
    }

    #[test]
    fn follows_the_xdg_variables_and_ignores_relative_ones() {
        let paths = resolve(&[
            ("HOME", "/home/a"),
            ("XDG_RUNTIME_DIR", "/run/user/1000"),
            ("XDG_CONFIG_HOME", "/cfg"),
            ("XDG_STATE_HOME", "relative"),
        ])
        .unwrap();
        assert_eq!(paths.store, PathBuf::from("/cfg/pup-kennel/projects.toml"));
        assert_eq!(paths.logs, PathBuf::from("/home/a/.local/state/pup-kennel/logs"));
    }

    #[test]
    fn says_what_is_missing() {
        assert_eq!(resolve(&[]), Err(PathsError::NoHome));
        assert_eq!(resolve(&[("HOME", "/home/a")]), Err(PathsError::NoRuntimeDir));
    }
}
