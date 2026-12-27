//! How saved projects are written down.

use std::{
    collections::{BTreeMap, HashSet},
    num::NonZeroU16,
    ops::Range,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use toml::Spanned;

use super::{DraftProblem, Saved, Settings, StoreError, draft::tidy_folder};
use crate::{Port, Project, ProjectId, words};

const VERSION: u32 = 1;
const COMMENT: &str = "# Projects saved in Pup Kennel. You can edit this file, but comments of your own are lost when Kennel saves.";

/// The part of the file that every version has.
#[derive(Deserialize)]
struct AnyVersion {
    version: Option<Spanned<i64>>,
}

/// The file, where a name that Kennel does not know is a mistake. So a typing error is never lost.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Read {
    #[serde(rename = "version")]
    _version: Option<i64>,
    #[serde(default, rename = "project")]
    projects: Vec<ReadProject>,
    #[serde(default)]
    port_names: BTreeMap<Port, String>,
    #[serde(default)]
    settings: Settings,
}

/// A project that knows where in the file it stands, for messages about it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadProject {
    id: Spanned<ProjectId>,
    name: Spanned<String>,
    dir: Spanned<PathBuf>,
    command: Spanned<String>,
    port: Option<Port>,
    auto_sleep_minutes: Option<NonZeroU16>,
}

#[derive(Serialize)]
struct Written<'a> {
    version: u32,
    #[serde(rename = "project", skip_serializing_if = "<[_]>::is_empty")]
    projects: &'a [Project],
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    port_names: &'a BTreeMap<Port, String>,
    settings: &'a Settings,
}

/// The text of the file.
pub(super) fn write(saved: &Saved) -> Result<String, toml::ser::Error> {
    let Saved { projects, port_names, settings } = saved;
    let text = toml::to_string(&Written { version: VERSION, projects, port_names, settings })?;
    Ok(format!("{COMMENT}\n\n{text}"))
}

/// Understand the text of the file. `path` is only for messages.
pub(super) fn read(path: &Path, bytes: &[u8]) -> Result<Saved, StoreError> {
    let broken = |at: usize, message: &str| {
        let line = 1 + bytes.iter().take(at).filter(|byte| **byte == b'\n').count();
        StoreError::Broken {
            path: path.to_owned(),
            message: format!("line {line}: {}", words::one_line(message)),
        }
    };
    let mistake = |error: &toml::de::Error| broken(error.span().map_or(0, |at| at.start), error.message());

    let text = std::str::from_utf8(bytes)
        .map_err(|error| broken(error.valid_up_to(), "there is something here that is not text"))?;
    // A newer version may have more fields, so its number is looked at before anything else.
    let any: AnyVersion = toml::from_str(text).map_err(|error| mistake(&error))?;
    if let Some(version) = any.version {
        match version.get_ref().cmp(&i64::from(VERSION)) {
            std::cmp::Ordering::Greater => return Err(StoreError::TooNew(path.to_owned())),
            std::cmp::Ordering::Less => return Err(broken(version.span().start, "there is no such version")),
            std::cmp::Ordering::Equal => {}
        }
    }

    let read: Read = toml::from_str(text).map_err(|error| mistake(&error))?;
    let mut ids = HashSet::new();
    let projects = read.projects.into_iter().map(|project| {
        if !ids.insert(project.id.get_ref().clone()) {
            let message = format!("the id \"{}\" is used twice", project.id.get_ref());
            return Err((project.id.span(), message));
        }
        project.check()
    });
    let projects = projects.collect::<Result<_, _>>().map_err(|(at, message)| broken(at.start, &message))?;
    let port_names = read.port_names.into_iter().map(|(port, name)| (port, words::one_line(&name))).collect();
    Ok(Saved { projects, port_names, settings: read.settings })
}

impl ReadProject {
    fn check(self) -> Result<Project, (Range<usize>, String)> {
        let name = words::one_line(self.name.get_ref());
        if name.is_empty() {
            return Err((self.name.span(), DraftProblem::NoName.to_string()));
        }
        if self.command.get_ref().trim().is_empty() {
            return Err((self.command.span(), DraftProblem::NoCommand.to_string()));
        }
        let dir = tidy_folder(self.dir.get_ref());
        if !dir.is_absolute() {
            let message = format!("the folder \"{}\" must start with / or ~/", dir.display());
            return Err((self.dir.span(), message));
        }
        Ok(Project {
            id: self.id.into_inner(),
            name,
            dir,
            command: self.command.into_inner(),
            port: self.port,
            auto_sleep_minutes: self.auto_sleep_minutes,
        })
    }
}
