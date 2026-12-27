//! A pretend laptop that answers what the window asks for.

use std::{
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
    thread,
    time::{Duration, Instant},
};

use kennel_core::{GroupKind, Overview, ProjectId, ProjectState, ProjectView, testing::demo_overview};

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
    let mut overview = demo_overview();
    match data {
        Data::Drawing => {}
        Data::Empty => {
            overview.projects.clear();
            overview.strays.clear();
            overview.ports.retain(|row| matches!(row.port.get(), 631 | 5432));
            overview.groups.retain(|group| matches!(group.kind, GroupKind::App | GroupKind::System));
        }
        Data::Crowded => {}
    }
    live(&mut overview, second);
    overview
}

/// Let the numbers move a little. The last second of the first minute is the one in the drawing.
fn live(overview: &mut Overview, second: u32) {
    let wave =
        |length: f32, height: f32| height * ((second as f32 - 59.0) / length * std::f32::consts::TAU).sin();
    overview.taken_at += Duration::from_secs(u64::from(second));
    let machine = &mut overview.machine;
    machine.cpu = (machine.cpu + wave(7.0, 3.0) + wave(23.0, 5.0)).clamp(1.0, 100.0);
    let shift = i64::from(second as i32 - 59) * 12_000_000 + (wave(11.0, 60_000_000.0) as i64);
    machine.memory.used = machine.memory.used.saturating_add_signed(shift.clamp(-900_000_000, 900_000_000));
    machine.network.incoming = (350_000.0 + wave(5.0, 300_000.0)) as u64;
}

struct Pretend {
    emit: Emit,
    data: Data,
    second: u32,
    overview: Overview,
    pace: Pace,
    /// Tasks that end later.
    pending: Vec<(Instant, Task)>,
}

/// Start the pretend worker.
pub fn start(emit: Emit, data: Data) -> Sender<Request> {
    let (requests, inbox) = mpsc::channel();
    thread::spawn(move || {
        let overview = overview(data, 59);
        let mut pretend =
            Pretend { emit, data, second: 59, overview, pace: Pace::Watching, pending: Vec::new() };
        pretend.look();
        pretend.work(&inbox);
    });
    requests
}

impl Pretend {
    fn look(&self) {
        (self.emit)(Event::Looked(Box::new(self.overview.clone())));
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
                live(&mut self.overview, self.second);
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
                let now = self.overview.taken_at;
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
                self.overview.strays.retain(|stray| !keys.contains(&stray.key));
                Outcome::Done(None)
            }
            _ => Outcome::Done(None),
        }
    }

    fn change(&mut self, id: &ProjectId, change: impl FnOnce(&mut ProjectView)) -> Outcome {
        if let Some(view) = self.overview.projects.iter_mut().find(|view| view.project.id == *id) {
            change(view);
        }
        Outcome::Done(None)
    }
}
