use std::{borrow::Borrow, fmt, num::NonZeroU16, path::PathBuf, str::FromStr};

use serde::{Deserialize, Serialize};

use super::Port;

/// A saved project: what to run, and where.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    /// Stable short name. It names the systemd unit and the log file, so it never changes.
    pub id: ProjectId,
    /// The name people see.
    pub name: String,
    /// The folder the command runs in.
    pub dir: PathBuf,
    /// The command, exactly as typed in a terminal.
    pub command: String,
    /// The port it normally listens on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<Port>,
    /// Put it to sleep after this many minutes without visitors. `None` means never.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_sleep_minutes: Option<NonZeroU16>,
}

/// What somebody fills in to save a project. [`crate::store::ProjectStore`] checks it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Draft {
    /// The name people see.
    pub name: String,
    /// The folder the command runs in.
    pub dir: PathBuf,
    /// The command, exactly as typed in a terminal.
    pub command: String,
    /// The port it normally listens on.
    pub port: Option<Port>,
    /// Put it to sleep after this many minutes without visitors.
    pub auto_sleep_minutes: Option<NonZeroU16>,
}

impl From<Project> for Draft {
    fn from(project: Project) -> Self {
        Self {
            name: project.name,
            dir: project.dir,
            command: project.command,
            port: project.port,
            auto_sleep_minutes: project.auto_sleep_minutes,
        }
    }
}

/// A project's stable short name: lower-case letters, digits and single dashes, at most 48 bytes.
///
/// These characters are safe in unit names, file names and terminals without quoting.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ProjectId(String);

/// The text has characters that a project id can't have.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("\"{0}\" is not a project id. Use lower-case letters, digits and single dashes")]
pub struct InvalidProjectId(String);

impl ProjectId {
    /// Longest id, in bytes.
    pub const MAX_LEN: usize = 48;

    /// Make an id from a name: `Ledgerly API (v2)` becomes `ledgerly-api-v2`.
    ///
    /// Letters outside ASCII are left out. A name without any usable letter becomes `project`.
    pub fn from_name(name: &str) -> Self {
        let mut id = String::with_capacity(name.len().min(Self::MAX_LEN));
        for character in name.chars() {
            if id.len() == Self::MAX_LEN {
                break;
            }
            if character.is_ascii_alphanumeric() {
                id.push(character.to_ascii_lowercase());
            } else if !id.is_empty() && !id.ends_with('-') {
                id.push('-');
            }
        }
        let id = id.trim_end_matches('-');
        Self(if id.is_empty() { "project".to_owned() } else { id.to_owned() })
    }

    /// The same id with a number behind it, for the second project with the same name.
    #[must_use]
    pub fn numbered(&self, number: u32) -> Self {
        let suffix = format!("-{number}");
        let keep = self.0.len().min(Self::MAX_LEN - suffix.len());
        Self(format!("{}{suffix}", self.0[..keep].trim_end_matches('-')))
    }

    /// The id as text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for ProjectId {
    type Err = InvalidProjectId;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let good_characters =
            text.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-');
        let good_dashes = !text.starts_with('-') && !text.ends_with('-') && !text.contains("--");
        if text.is_empty() || text.len() > Self::MAX_LEN || !good_characters || !good_dashes {
            return Err(InvalidProjectId(text.to_owned()));
        }
        Ok(Self(text.to_owned()))
    }
}

impl TryFrom<String> for ProjectId {
    type Error = InvalidProjectId;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse()
    }
}

impl From<ProjectId> for String {
    fn from(id: ProjectId) -> Self {
        id.0
    }
}

impl Borrow<str> for ProjectId {
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ProjectId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Project {
    /// Whether the command starts Docker or Podman containers. They run outside the project's own
    /// group of processes, so sleep can't reach them and stopping takes longer.
    pub fn uses_containers(&self) -> bool {
        let words: Vec<&str> = self.command.split_whitespace().collect();
        words.iter().any(|word| matches!(*word, "docker-compose" | "podman-compose"))
            || words.windows(2).any(|pair| {
                matches!(pair[0], "docker" | "podman") && matches!(pair[1], "compose" | "run" | "start")
            })
    }

    /// Whether the project can be put to sleep.
    pub fn can_sleep(&self) -> bool {
        !self.uses_containers()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(command: &str) -> Project {
        Project {
            id: ProjectId::from_name("test"),
            name: "test".into(),
            dir: "/tmp".into(),
            command: command.into(),
            port: None,
            auto_sleep_minutes: None,
        }
    }

    #[test]
    fn makes_ids_from_names() {
        assert_eq!(ProjectId::from_name("Ledgerly API (v2)").as_str(), "ledgerly-api-v2");
        assert_eq!(ProjectId::from_name("  payrollx_server ").as_str(), "payrollx-server");
        assert_eq!(ProjectId::from_name("کام").as_str(), "project");
        assert_eq!(ProjectId::from_name("").as_str(), "project");
    }

    #[test]
    fn made_ids_are_always_valid() {
        let long = "a very long project name ".repeat(9);
        for name in ["Ledgerly", "x", "--", "a--b", "é", long.as_str()] {
            let id = ProjectId::from_name(name);
            assert_eq!(id.as_str().parse::<ProjectId>().as_ref(), Ok(&id), "{name:?}");
            let second = id.numbered(12);
            assert_eq!(second.as_str().parse::<ProjectId>().as_ref(), Ok(&second), "{name:?}");
        }
    }

    #[test]
    fn refuses_ids_that_could_escape_a_file_name() {
        for text in ["", "../etc", "a/b", "A", "a b", "-a", "a-", "a--b", "a.service", "a\n"] {
            assert!(text.parse::<ProjectId>().is_err(), "{text:?}");
        }
    }

    #[test]
    fn knows_commands_that_start_containers() {
        for command in
            ["docker compose up", "docker-compose up -d", "cd api && docker compose up", "podman run x"]
        {
            assert!(!project(command).can_sleep(), "{command}");
        }
        for command in ["npm run dev", "node docker.js", "npm run docker"] {
            assert!(project(command).can_sleep(), "{command}");
        }
    }
}
