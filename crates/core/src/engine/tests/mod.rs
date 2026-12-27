//! The engine on a pretend Linux. The files of the projects are real.

mod watcher;

use std::{num::NonZeroU16, path::Path};

use serde::Serialize;

use crate::{Project, Unit, store::ProjectStore, testing::FakeLinux};

/// Save projects the way a person would write them by hand.
fn save(folder: &Path, projects: &[Project]) -> ProjectStore {
    #[derive(Serialize)]
    struct File<'a> {
        version: u32,
        project: &'a [Project],
    }
    let path = folder.join("projects.toml");
    std::fs::write(&path, toml::to_string(&File { version: 1, project: projects }).unwrap()).unwrap();
    ProjectStore::new(path)
}

/// The same project with automatic sleep.
fn drowsy(project: Project, minutes: u16) -> Project {
    Project { auto_sleep_minutes: NonZeroU16::new(minutes), ..project }
}

/// Look at a running project, or change it.
fn unit<T>(linux: &FakeLinux, id: &str, with: impl FnOnce(&mut Unit) -> T) -> T {
    with(linux.state().units.iter_mut().find(|unit| unit.project.as_str() == id).unwrap())
}
