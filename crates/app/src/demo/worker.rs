//! A pretend worker that answers what the window asks for.

use std::{
    path::Path,
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
    thread,
    time::{Duration, Instant},
};

use kennel_core::{
    Draft, HolderKind, ProjectId, autostart::StartupProgram, detect::Suggestion, store::DraftProblem,
    testing::HOME, words::one_line,
};

use super::laptop::{Data, Laptop};
use crate::{
    messages::{Event, Offer, Outcome, Pace, Request, Task},
    window::Emit,
};

/// How long a task takes, and how long somebody needs to pick a folder.
const TASK: Duration = Duration::from_millis(700);

struct Pretend {
    emit: Emit,
    data: Data,
    laptop: Laptop,
    pace: Pace,
    /// Tasks that end later.
    pending: Vec<(Instant, Task)>,
    /// The project whose output somebody reads.
    followed: Option<ProjectId>,
    startup: Vec<StartupProgram>,
}

/// Start the pretend worker.
pub fn start(emit: Emit, data: Data) -> Sender<Request> {
    let (requests, inbox) = mpsc::channel();
    thread::spawn(move || {
        let laptop = Laptop::new(data);
        let mut pretend = Pretend {
            emit,
            data,
            laptop,
            pace: Pace::Watching,
            pending: Vec::new(),
            followed: None,
            startup: startup(),
        };
        pretend.look();
        pretend.work(&inbox);
    });
    requests
}

/// What starts at login.
pub fn startup() -> Vec<StartupProgram> {
    let program = |name: &str, about: &str, is_on, from_system| StartupProgram {
        id: format!("{}.desktop", name.to_lowercase().replace(' ', "-")),
        name: name.to_owned(),
        about: about.to_owned(),
        is_on,
        from_system,
    };
    vec![
        program("Bluetooth", "Manage Bluetooth devices", true, true),
        program("Docker Desktop", "Containers on your laptop", false, false),
        program("Slack", "Messages from your team", true, false),
        program("Update Manager", "Looks for updates", true, true),
    ]
}

/// The output of a project after so many seconds.
pub fn log(id: &ProjectId, second: u32) -> Vec<String> {
    let mut lines: Vec<String> = [
        "> dev",
        "> next dev",
        "",
        "   ▲ Next.js 16.1.0 (Turbopack)",
        "   - Local:        http://localhost:3000",
        "   - Network:      http://192.168.1.20:3000",
        "",
        " ✓ Starting...",
        " ✓ Ready in 1184ms",
        " ○ Compiling / ...",
        " ✓ Compiled / in 2.1s",
    ]
    .map(str::to_owned)
    .into();
    lines.extend(
        (1..second.saturating_sub(57))
            .map(|visit| format!(" GET /api/{id}/invoices?page={visit} 200 in {}ms", 11 + visit * 7 % 40)),
    );
    lines
}

/// A task that did not work, with everything a message can show.
pub fn failure(id: &ProjectId) -> Outcome {
    Outcome::Failed {
        message: "\"PayrollX server\" stopped right after the start (exit code 1)".into(),
        last_lines: [
            "> payrollx-server@2.4.0 start",
            "> node dist/server.js",
            "",
            "Error: listen EADDRINUSE: address already in use :::8080",
            "    at Server.setupListenHandle [as _listen2] (node:net:1908:16)",
            "    at listenInCluster (node:net:1965:12)",
        ]
        .map(str::to_owned)
        .into(),
        offer: Some(Offer::Instead(
            "Stop debate-lab and start".into(),
            Task::Start { id: id.clone(), take_port: true },
        )),
    }
}

/// What a folder says about itself.
pub fn suggestion(dir: &Path) -> Suggestion {
    let folder = dir.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let in_containers = folder.contains("shop");
    let draft = Draft {
        name: folder,
        dir: dir.to_owned(),
        command: if in_containers { "docker compose up" } else { "npm run dev" }.into(),
        port: 3000.try_into().ok(),
        auto_sleep_minutes: None,
    };
    let other_commands = ["npm start", "npm run storybook", "npm run worker -- --watch"];
    Suggestion { draft, other_commands: other_commands.map(str::to_owned).into() }
}

impl Pretend {
    fn look(&self) {
        (self.emit)(Event::Looked(Box::new(self.laptop.look())));
    }

    fn work(&mut self, inbox: &Receiver<Request>) {
        let mut next_look = Instant::now();
        loop {
            let every = match self.pace {
                Pace::Watching => Some(Duration::from_secs(1)),
                Pace::Background => Some(Duration::from_secs(3)),
                Pace::Paused => None,
            };
            let now = Instant::now();
            if let Some(every) = every
                && now >= next_look
            {
                self.laptop.second += 1;
                self.look();
                self.show_log();
                next_look = now + every;
            }
            while let Some(place) = self.pending.iter().position(|(end, _)| *end <= now) {
                let (_, task) = self.pending.remove(place);
                let outcome = self.finish(&task);
                self.look();
                (self.emit)(Event::Ended(task, outcome));
            }
            let wake = self.pending.iter().map(|(end, _)| *end).chain(every.map(|_| next_look)).min();
            let wait = wake.map_or(Duration::from_secs(3600), |wake| wake.saturating_duration_since(now));
            match inbox.recv_timeout(wait) {
                Ok(request) => self.answer(request),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn show_log(&self) {
        if let Some(id) = &self.followed {
            (self.emit)(Event::Log(id.clone(), log(id, self.laptop.second)));
        }
    }

    fn answer(&mut self, request: Request) {
        // So that somebody who tries the demo sees what the real worker would get.
        eprintln!("{request:?}");
        match request {
            Request::Pace(pace) => self.pace = pace,
            Request::Do(task) => {
                (self.emit)(Event::Began(task.clone()));
                self.pending.push((Instant::now() + TASK, task));
            }
            Request::Suggest(dir) => {
                if dir.starts_with(Path::new(HOME).join("Dev")) {
                    let suggestion = suggestion(&dir);
                    (self.emit)(Event::Suggested(dir, suggestion));
                }
            }
            Request::PickFolder(_) if self.data == Data::Empty => (self.emit)(Event::NoFolderDialog),
            Request::PickFolder(_) => {
                thread::sleep(TASK);
                (self.emit)(Event::Picked(Some(Path::new(HOME).join("Dev/recipe-box"))));
            }
            Request::FollowLog(id) => {
                self.followed = id;
                self.show_log();
            }
            Request::ListStartup => (self.emit)(Event::Startup(self.startup.clone())),
            Request::SetSettings(settings) => (self.emit)(Event::Settings(settings)),
            Request::OpenPage(_) | Request::OpenFolder(_) | Request::OpenLog(_) => {}
        }
    }

    fn finish(&mut self, task: &Task) -> Outcome {
        let mut says = None;
        match task {
            Task::Start { id, take_port: false } if id.as_str() == "payrollx-server" => return failure(id),
            Task::Start { id, take_port } => {
                if *take_port && let Some(first) = self.laptop.look().strays.first() {
                    self.laptop.stop_servers(&[first.key]);
                }
                self.laptop.run(id);
                says = self.laptop.project(id).and_then(|view| {
                    Some(format!("{} listens on port {}", one_line(&view.project.name), view.project.port?))
                });
            }
            Task::Restart(id) | Task::Wake(id) => self.laptop.run(id),
            Task::Sleep(id) => self.laptop.sleep(id),
            Task::Stop { id, .. } => self.laptop.stop(id),
            Task::StopStrays(keys) => self.laptop.stop_servers(keys),
            Task::ClosePort { port, sure } => {
                let holder = self.laptop.row(*port).map(|row| row.holder.clone());
                if let Some(holder) = holder
                    && !sure
                    && matches!(holder.kind, HolderKind::App(_))
                {
                    return failed(format!(
                        "Port {port} is used by {}, which is not a dev server",
                        one_line(&holder.name)
                    ));
                }
                self.laptop.close(*port);
                says = Some(format!("Port {port} is free"));
            }
            Task::Add(draft) | Task::Update(_, draft) => {
                let id = if let Task::Update(id, _) = task { Some(id) } else { None };
                if let Some(problem) = self.problem(id, draft) {
                    return failed(problem.to_string());
                }
                self.laptop.save(id, draft);
            }
            Task::Remove(id) => self.laptop.remove(id),
            Task::QuitApp { name, .. } => {
                self.laptop.quit(name);
                says = Some(format!("{name} has quit"));
            }
            Task::SwitchStartup { id, is_on } => {
                for program in self.startup.iter_mut().filter(|program| program.id == *id) {
                    program.is_on = *is_on;
                }
                (self.emit)(Event::Startup(self.startup.clone()));
            }
        }
        Outcome::Done(says)
    }

    /// The checks of the real store that are easy to pretend.
    fn problem(&self, id: Option<&ProjectId>, draft: &Draft) -> Option<DraftProblem> {
        let is_other = |other: &ProjectId| Some(other) != id;
        if draft.name.trim().is_empty() {
            Some(DraftProblem::NoName)
        } else if self.laptop.look().projects.iter().any(|view| {
            view.project.name.eq_ignore_ascii_case(draft.name.trim()) && is_other(&view.project.id)
        }) {
            Some(DraftProblem::NameTaken(draft.name.clone()))
        } else if draft.command.trim().is_empty() {
            Some(DraftProblem::NoCommand)
        } else if !draft.dir.starts_with(HOME) {
            Some(DraftProblem::NoFolder(draft.dir.clone()))
        } else {
            None
        }
    }
}

fn failed(message: String) -> Outcome {
    Outcome::Failed { message, last_lines: Vec::new(), offer: None }
}
