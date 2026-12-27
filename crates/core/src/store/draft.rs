//! What somebody filled in, tidied up and checked.

use std::{
    env,
    path::{Path, PathBuf},
};

use super::DraftProblem;
use crate::{Draft, Project, words};

/// Tidy up a draft, and say what keeps it from being saved.
///
/// `others` are the projects that must have another name. `kept` is the folder that the project has
/// already: it may be gone, so that people can still rename such a project.
pub(super) fn check<'a>(
    draft: &Draft,
    mut others: impl Iterator<Item = &'a Project>,
    kept: Option<&Path>,
) -> Result<Draft, DraftProblem> {
    let name = words::one_line(&draft.name);
    if name.is_empty() {
        return Err(DraftProblem::NoName);
    }
    if name.chars().count() > Draft::MAX_NAME {
        return Err(DraftProblem::LongName);
    }
    let lower_case = name.to_lowercase();
    if let Some(other) = others.find(|other| other.name.to_lowercase() == lower_case) {
        return Err(DraftProblem::NameTaken(other.name.clone()));
    }

    let command = draft.command.trim();
    if command.is_empty() {
        return Err(DraftProblem::NoCommand);
    }
    if command.contains(char::is_control) {
        return Err(DraftProblem::BrokenCommand);
    }
    if command.ends_with('&') && !command.ends_with("&&") {
        return Err(DraftProblem::Background);
    }
    if let Some(option) = detach_option(command) {
        return Err(DraftProblem::Detached(option.to_owned()));
    }

    let dir = tidy_folder(&draft.dir);
    if !dir.is_absolute() || !(dir.is_dir() || kept == Some(&dir)) {
        return Err(DraftProblem::NoFolder(dir));
    }
    Ok(Draft {
        name,
        dir,
        command: command.to_owned(),
        port: draft.port,
        auto_sleep_minutes: draft.auto_sleep_minutes,
    })
}

/// The folder without `~` at the start and without a slash at the end.
pub(super) fn tidy_folder(dir: &Path) -> PathBuf {
    let full = match (dir.strip_prefix("~"), env::home_dir()) {
        (Ok(below_home), Some(home)) => home.join(below_home),
        _ => dir.to_owned(),
    };
    full.components().collect()
}

/// The option that lets a container command leave at once, such as `-d` in `docker compose up -d`.
fn detach_option(command: &str) -> Option<&str> {
    command.split(['&', '|', ';']).find_map(|part| {
        let mut words = part.split_whitespace();
        words.find(|word| matches!(*word, "docker" | "podman" | "docker-compose" | "podman-compose"))?;
        let verb = words.find(|word| matches!(*word, "up" | "run"))?;
        let mut words = words.peekable();
        while let Some(word) = words.next() {
            let bundle =
                word.strip_prefix('-').map(|letters| letters.trim_start_matches(['i', 't', 'P', 'q']));
            if bundle.is_some_and(|letters| letters.starts_with('d')) {
                return Some("-d");
            }
            if word == "--detach" || word == "--detach=true" {
                return Some(word);
            }
            if verb == "run" {
                if !word.starts_with('-') {
                    return None; // The image. What follows are options for the program inside.
                }
                let stands_alone = word.contains('=')
                    || bundle == Some("")
                    || matches!(
                        word,
                        "--rm" | "--init" | "--privileged" | "--read-only" | "--interactive" | "--tty"
                    );
                if !stands_alone {
                    words.next_if(|value| !value.starts_with('-'));
                }
            }
        }
        None
    })
}
