//! A pretend laptop that answers what the window asks for.

use std::{
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
    thread,
    time::{Duration, Instant},
};

use kennel_core::{
    Agent, AppGroup, ExitReason, GroupKind, Headline, Holder, HolderKind, Mood, Origin, Overview, Port,
    PortRow, ProcessKey, Project, ProjectId, ProjectState, ProjectView, Reach, Stray, Topic,
    testing::{demo_overview, port, project, sample_time},
};

use crate::{
    messages::{Event, Outcome, Pace, Request, Task},
    window::Emit,
};

/// Which pretend laptop to show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Data {
    /// The one from the design drawing.
    #[default]
    Drawing,
    /// Many projects, long names and every state.
    Crowded,
    /// Nothing saved, and nothing left running.
    Empty,
}

impl Data {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "drawing" => Some(Self::Drawing),
            "crowded" => Some(Self::Crowded),
            "empty" => Some(Self::Empty),
            _ => None,
        }
    }
}

/// How the pretend laptop looks after so many seconds.
pub fn overview(data: Data, second: u32) -> Overview {
    live(&laptop(data), second)
}

fn laptop(data: Data) -> Overview {
    let mut overview = demo_overview();
    match data {
        Data::Drawing => {}
        Data::Empty => {
            overview.projects.clear();
            overview.strays.clear();
            overview.ports.retain(|row| matches!(row.port.get(), 631 | 5432));
            overview.groups.retain(|group| matches!(group.kind, GroupKind::App | GroupKind::System));
        }
        Data::Crowded => crowd(&mut overview),
    }
    overview
}

/// Every state, long and Urdu names, ports with one and five digits, and a lot of everything.
fn crowd(overview: &mut Overview) {
    let server = overview.strays[0].clone();
    let holder = |name: &str| Holder { name: name.into(), kind: HolderKind::Stray(server.key) };
    let mut add = |name: &str, command: &str, number: u16, state: ProjectState| {
        let project = Project { port: Port::try_from(number).ok(), ..project(name, command, None) };
        let runs =
            !matches!(state, ProjectState::Off | ProjectState::Failed(_) | ProjectState::FolderMissing);
        overview.projects.push(ProjectView {
            ports: project.port.into_iter().filter(|_| runs).collect(),
            project,
            state,
            since: runs.then(|| sample_time() - Duration::from_secs(u64::from(number) * 60)),
            cpu: 145.0,
            memory: 11 << 28,
            swapped: 0,
            port_taken_by: None,
        });
    };
    add(
        "A name with sixty characters, which is the longest there can be",
        "npm run dev",
        54321,
        ProjectState::Awake,
    );
    add(
        "کھاتہ بک، دکان کا حساب",
        "pnpm --filter web run dev --host 0.0.0.0 --port 65535",
        65535,
        ProjectState::Awake,
    );
    add("Boot loader", "make run", 7, ProjectState::Starting);
    add("Shop containers", "docker compose up", 8443, ProjectState::Awake);
    add("Worker without a port", "npm run worker", 0, ProjectState::Awake);
    add("Broken build", "npm run dev", 3010, ProjectState::Failed(ExitReason::Code(1)));
    add("Moved away", "npm run dev", 3011, ProjectState::FolderMissing);
    add("Editor", "npm run dev", 3012, ProjectState::Elsewhere(Origin::App("VS Code".into())));
    add("Agent", "npm run dev", 3013, ProjectState::Elsewhere(Origin::Agent(Agent::ClaudeCode)));
    for number in 1..=14 {
        add(&format!("Service {number}"), "npm start", 9000 + number, ProjectState::Off);
    }
    overview.projects[2].port_taken_by = Some(holder("debate-lab"));
    overview.strays.push(Stray {
        key: ProcessKey { pid: 7300, start_ticks: 1 },
        name: "playground".into(),
        origin: Origin::Terminal,
        left_running: false,
        ports: vec![port(4321)],
        ..server.clone()
    });
    for number in (0..24).map(|step| 20_000 + step * 777) {
        overview.ports.push(PortRow {
            port: port(number),
            reach: if number % 2 == 0 { Reach::Network } else { Reach::ThisLaptop },
            holder: Holder {
                name: if number % 5 == 0 { "A helper with a long name" } else { "Discord" }.into(),
                kind: HolderKind::App(server.key),
            },
            label: None,
        });
    }
    for number in 1..20 {
        overview.groups.push(AppGroup {
            kind: GroupKind::App,
            name: format!("Small app {number}"),
            memory: 20 << 20,
            cpu: 0.0,
            processes: 1,
        });
    }
    overview.headline = Headline {
        mood: Mood::Strained,
        topic: Topic::Memory,
        text: "Memory is full: A name with sixty characters, which is the longest there can be holds 9.2 of your 16 GB.".into(),
    };
}

/// Let the numbers move a little. The last second of the first minute is the one in the drawing.
fn live(laptop: &Overview, second: u32) -> Overview {
    let mut overview = laptop.clone();
    let wave =
        |length: f32, height: f32| height * ((second as f32 - 59.0) / length * std::f32::consts::TAU).sin();
    overview.taken_at += Duration::from_secs(u64::from(second));
    let machine = &mut overview.machine;
    machine.cpu = (machine.cpu + wave(7.0, 3.0) + wave(23.0, 5.0)).clamp(1.0, 100.0);
    let shift = i64::from(second as i32 - 59) * 12_000_000 + (wave(11.0, 60_000_000.0) as i64);
    machine.memory.used = machine.memory.used.saturating_add_signed(shift.clamp(-900_000_000, 900_000_000));
    machine.network.incoming = (350_000.0 + wave(5.0, 300_000.0)) as u64;
    overview
}

struct Pretend {
    emit: Emit,
    second: u32,
    laptop: Overview,
    pace: Pace,
    /// Tasks that end later.
    pending: Vec<(Instant, Task)>,
}

/// Start the pretend worker.
pub fn start(emit: Emit, data: Data) -> Sender<Request> {
    let (requests, inbox) = mpsc::channel();
    thread::spawn(move || {
        let laptop = laptop(data);
        let mut pretend = Pretend { emit, second: 59, laptop, pace: Pace::Watching, pending: Vec::new() };
        pretend.look();
        pretend.work(&inbox);
    });
    requests
}

impl Pretend {
    fn look(&self) {
        (self.emit)(Event::Looked(Box::new(live(&self.laptop, self.second))));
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
            if every.is_some() && now >= next_look {
                self.second += 1;
                self.look();
                next_look = now + every.unwrap_or_default();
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

    fn answer(&mut self, request: Request) {
        match request {
            Request::Pace(pace) => self.pace = pace,
            Request::Do(task) => {
                (self.emit)(Event::Began(task.clone()));
                self.pending.push((Instant::now() + Duration::from_millis(700), task));
            }
            other => eprintln!("asked for {other:?}"),
        }
    }

    fn finish(&mut self, task: &Task) -> Outcome {
        match task {
            Task::Start { id, .. } | Task::Restart(id) | Task::Wake(id) => {
                let now = live(&self.laptop, self.second).taken_at;
                self.change(id, |view| {
                    view.state = ProjectState::Awake;
                    view.ports = view.project.port.into_iter().collect();
                    view.since = Some(now);
                    (view.memory, view.cpu) = (120 << 20, 3.0);
                })
            }
            Task::Sleep(id) => self.change(id, |view| {
                view.state = ProjectState::Asleep;
                (view.memory, view.cpu) = (3 << 20, 0.0);
            }),
            Task::Stop { id, .. } => self.change(id, |view| {
                view.state = ProjectState::Off;
                view.ports.clear();
                view.since = None;
            }),
            Task::StopStrays(keys) => {
                self.laptop.strays.retain(|stray| !keys.contains(&stray.key));
                Outcome::Done(None)
            }
            _ => Outcome::Done(None),
        }
    }

    fn change(&mut self, id: &ProjectId, change: impl FnOnce(&mut ProjectView)) -> Outcome {
        if let Some(view) = self.laptop.projects.iter_mut().find(|view| view.project.id == *id) {
            change(view);
        }
        Outcome::Done(None)
    }
}
