//! The pretend laptop, and how it changes.

use std::time::Duration;

use kennel_core::{
    Agent, AppGroup, Draft, ExitReason, GroupKind, Headline, Holder, HolderKind, Mood, Origin, Overview,
    Port, PortRow, ProcessKey, Project, ProjectId, ProjectState, ProjectView, Reach, Stray, Topic,
    testing::{demo_overview, port, project, sample_time},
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

/// A laptop that does what it is told.
pub struct Laptop {
    overview: Overview,
    /// Seconds since it was made. The first look is the last one of its first minute.
    pub second: u32,
}

impl Laptop {
    pub fn new(data: Data) -> Self {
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
        Self { overview, second: 59 }
    }

    /// How it looks now.
    pub fn look(&self) -> Overview {
        live(&self.overview, self.second)
    }

    pub fn project(&self, id: &ProjectId) -> Option<&ProjectView> {
        self.overview.projects.iter().find(|view| view.project.id == *id)
    }

    pub fn row(&self, port: Port) -> Option<&PortRow> {
        self.overview.ports.iter().find(|row| row.port == port)
    }

    /// Start or wake a project.
    pub fn run(&mut self, id: &ProjectId) {
        let now = self.look().taken_at;
        let Some(view) = self.overview.projects.iter_mut().find(|view| view.project.id == *id) else {
            return;
        };
        view.state = ProjectState::Awake;
        view.ports = view.project.port.into_iter().collect();
        view.since = Some(now);
        view.port_taken_by = None;
        (view.memory, view.cpu) = (120 << 20, 3.0);
        let holder = Holder { name: view.project.name.clone(), kind: HolderKind::Project(id.clone()) };
        for port in view.ports.clone() {
            self.overview.ports.retain(|row| row.port != port);
            let row = PortRow { port, reach: Reach::ThisLaptop, holder: holder.clone(), label: None };
            self.overview.ports.push(row);
        }
        self.overview.ports.sort_by_key(|row| row.port);
        self.overview.groups.retain(|group| group.kind != GroupKind::Project(id.clone()));
        self.overview.groups.push(AppGroup {
            kind: GroupKind::Project(id.clone()),
            name: holder.name,
            memory: 120 << 20,
            cpu: 3.0,
            processes: 3,
        });
    }

    pub fn sleep(&mut self, id: &ProjectId) {
        if let Some(view) = self.overview.projects.iter_mut().find(|view| view.project.id == *id) {
            view.state = ProjectState::Asleep;
            (view.memory, view.cpu) = (3 << 20, 0.0);
        }
    }

    pub fn stop(&mut self, id: &ProjectId) {
        if let Some(view) = self.overview.projects.iter_mut().find(|view| view.project.id == *id) {
            view.state = ProjectState::Off;
            view.ports.clear();
            view.since = None;
        }
        self.let_go(&HolderKind::Project(id.clone()));
    }

    pub fn stop_servers(&mut self, keys: &[ProcessKey]) {
        self.overview.strays.retain(|stray| !keys.contains(&stray.key));
        for key in keys {
            self.let_go(&HolderKind::Stray(*key));
        }
    }

    /// An app is gone.
    pub fn quit(&mut self, name: &str) {
        self.overview.groups.retain(|group| group.name != name);
        self.overview.ports.retain(|row| row.holder.name != name);
    }

    /// Stop whoever holds this port.
    pub fn close(&mut self, port: Port) {
        match self.row(port).map(|row| row.holder.kind.clone()) {
            Some(HolderKind::Project(id)) => self.stop(&id),
            Some(HolderKind::Stray(key)) => self.stop_servers(&[key]),
            Some(kind) => self.let_go(&kind),
            None => {}
        }
    }

    /// Save a new project, or change the one with this id.
    pub fn save(&mut self, id: Option<&ProjectId>, draft: &Draft) {
        let id = id.cloned().unwrap_or_else(|| ProjectId::from_name(&draft.name));
        let project = Project {
            id: id.clone(),
            name: draft.name.clone(),
            dir: draft.dir.clone(),
            command: draft.command.clone(),
            port: draft.port,
            auto_sleep_minutes: draft.auto_sleep_minutes,
        };
        if let Some(view) = self.overview.projects.iter_mut().find(|view| view.project.id == id) {
            view.project = project;
            return;
        }
        self.overview.projects.push(ProjectView {
            project,
            state: ProjectState::Off,
            ports: Vec::new(),
            since: None,
            cpu: 0.0,
            memory: 0,
            swapped: 0,
            port_taken_by: None,
        });
    }

    pub fn remove(&mut self, id: &ProjectId) {
        self.stop(id);
        self.overview.projects.retain(|view| view.project.id != *id);
    }

    /// This holder is gone, and so are its ports and its memory.
    fn let_go(&mut self, holder: &HolderKind) {
        self.overview.ports.retain(|row| row.holder.kind != *holder);
        self.overview.groups.retain(|group| match (&group.kind, holder) {
            (GroupKind::Project(id), HolderKind::Project(gone)) => id != gone,
            (GroupKind::Stray(key), HolderKind::Stray(gone)) => key != gone,
            _ => true,
        });
    }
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
    let shift = (i64::from(second) - 59) * 12_000_000 + (wave(11.0, 60_000_000.0) as i64);
    machine.memory.used = machine.memory.used.saturating_add_signed(shift.clamp(-900_000_000, 900_000_000));
    machine.network.incoming = (350_000.0 + wave(5.0, 300_000.0)) as u64;
    overview
}
