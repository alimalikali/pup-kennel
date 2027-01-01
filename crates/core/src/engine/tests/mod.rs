//! The engine on a pretend Linux. The files and folders of the projects are real.

mod close_port;
mod kennel;
mod monitor;
mod quit_app;
mod watcher;

use std::{fs, num::NonZeroU16, path::Path, sync::Arc, time::Duration};

use serde::Serialize;
use tempfile::TempDir;

use crate::{
    Project, ProjectId, Unit,
    engine::Kennel,
    store::ProjectStore,
    testing::{FakeClock, FakeLinux, UID, project},
};

/// Save projects the way a person would write them by hand.
fn save(folder: &Path, projects: &[Project]) -> ProjectStore {
    #[derive(Serialize)]
    struct File<'a> {
        version: u32,
        project: &'a [Project],
    }
    let path = folder.join("projects.toml");
    fs::write(&path, toml::to_string(&File { version: 1, project: projects }).unwrap()).unwrap();
    ProjectStore::new(path)
}

/// The same project with automatic sleep.
fn drowsy(project: Project, minutes: u16) -> Project {
    Project { auto_sleep_minutes: NonZeroU16::new(minutes), ..project }
}

fn id(text: &str) -> ProjectId {
    text.parse().unwrap()
}

/// Look at a running project, or change it.
fn unit<T>(linux: &FakeLinux, id: &str, with: impl FnOnce(&mut Unit) -> T) -> T {
    with(linux.state().units.iter_mut().find(|unit| unit.project.as_str() == id).unwrap())
}

/// A browser that a running project opened.
fn open_firefox(linux: &FakeLinux, project: &str, pid: u32) {
    linux.process(pid, 900, "firefox").args(&["/usr/lib/firefox/firefox", "http://localhost:3000"]);
    unit(linux, project, |unit| unit.pids.push(pid));
}

/// A pretend laptop with a real home folder.
struct Laptop {
    linux: FakeLinux,
    clock: FakeClock,
    home: TempDir,
}

/// The number of the pretend process that Kennel runs in: a command in a terminal.
const KENNEL: u32 = 402;

impl Laptop {
    fn new() -> Self {
        let laptop =
            Self { linux: FakeLinux::new(), clock: FakeClock::default(), home: tempfile::tempdir().unwrap() };
        laptop.linux.process(300, 900, "gnome-terminal-").args(&["/usr/libexec/gnome-terminal-server"]);
        laptop.linux.process(400, 300, "bash").terminal(400);
        laptop.linux.process(KENNEL, 400, "kennel").args(&["kennel", "close", "3000"]).terminal(400);
        laptop
    }

    /// A project with a folder of its own. It is not saved yet.
    fn project(&self, name: &str, command: &str, port: impl Into<Option<u16>>) -> Project {
        let project = project(name, command, port);
        Project { dir: self.folder(project.id.as_str()).into(), ..project }
    }

    /// A folder with a project in it.
    fn folder(&self, name: &str) -> String {
        let folder = self.home.path().join("Dev").join(name);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("package.json"), format!(r#"{{ "name": "{name}" }}"#)).unwrap();
        folder.to_str().unwrap().to_owned()
    }

    fn save(&self, projects: &[Project]) -> ProjectStore {
        save(self.home.path(), projects)
    }

    /// `npm run dev` in a terminal: a shell with this number, and three processes above it.
    fn dev_server(&self, shell: u32, name: &str, port: u16) -> &Self {
        let dir = self.folder(name);
        self.linux.process(shell, 300, "bash").cwd(&dir).terminal(shell);
        self.linux.process(shell + 1, shell, "npm run dev").args(&["npm run dev"]).exe("/usr/bin/node");
        self.linux.process(shell + 2, shell + 1, "sh").args(&["sh", "-c", "next dev"]);
        self.linux.process(shell + 3, shell + 2, "node").args(&["node", "server.js"]).exe("/usr/bin/node");
        self.linux.process(shell + 4, shell + 3, "esbuild").args(&["esbuild", "--service"]);
        for pid in shell + 1..=shell + 4 {
            let mut state = self.linux.state();
            let key = state.snapshot.process(pid).unwrap().key;
            state.details.entry(key).or_default().cwd = Some(dir.clone().into());
        }
        self.linux.listen(shell + 3, port);
        self
    }

    /// These projects are saved.
    fn kennel(&self, projects: &[Project]) -> Kennel {
        Kennel::new(
            self.save(projects),
            Arc::new(self.linux.clone()),
            Arc::new(self.linux.clone()),
            Box::new(self.linux.probe()),
            Box::new(self.clock.clone()),
            UID,
            self.home.path().to_owned(),
        )
        .running_as(KENNEL)
    }

    /// Let something happen after this many milliseconds.
    fn at(&self, milliseconds: u64, event: impl FnOnce(&FakeLinux) + Send + 'static) -> &Self {
        let linux = self.linux.clone();
        self.clock.at(Duration::from_millis(milliseconds), move || event(&linux));
        self
    }

    /// The changes that were asked for, without the questions.
    fn changes(&self) -> Vec<String> {
        self.linux.calls().into_iter().filter(|call| call != "failures").collect()
    }

    fn lives(&self, pid: u32) -> bool {
        self.linux.state().snapshot.process(pid).is_some()
    }
}
