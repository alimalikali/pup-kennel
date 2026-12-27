//! What the window knows, and what follows from an event or a click. Nothing in here draws or waits.

use std::path::PathBuf;

use kennel_core::{Mood, Overview, ProcessKey, ProjectId, Stray, store::Settings, traits::Stop};

use crate::{
    messages::{Event, Outcome, Request, Task},
    present::{
        entries,
        memory::memory,
        ports::ports,
        readings::{History, readings},
    },
    ui::{self, Action, Entry, MemoryPart, PortItem, Reading},
};

/// What the window should do after something happened.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// Ask the worker for something.
    Ask(Request),
}

/// Everything the window shows, ready to be drawn.
#[derive(Debug, Default, PartialEq)]
pub struct View {
    pub headline: String,
    pub mood: ui::Mood,
    pub readings: Vec<Reading>,
    pub projects: Vec<Entry>,
    pub left_running: Vec<Entry>,
    pub stop_all: String,
    pub others: Vec<Entry>,
    pub ports: Vec<PortItem>,
    pub memory: Vec<MemoryPart>,
    pub panel_icon: bool,
}

/// What the window knows.
#[derive(Debug, Default)]
pub struct State {
    home: PathBuf,
    /// Room for the memory bar.
    pub width: f32,
    overview: Option<Overview>,
    history: History,
    /// Tasks that were asked for and have not ended.
    running: Vec<Task>,
    settings: Settings,
}

impl State {
    pub fn new(home: PathBuf) -> Self {
        Self { home, ..Self::default() }
    }

    /// Whether there is anything to show yet.
    pub fn has_looked(&self) -> bool {
        self.overview.is_some()
    }

    /// Take in what the worker says.
    pub fn hear(&mut self, event: Event) -> Vec<Effect> {
        match event {
            Event::Looked(overview) => {
                self.history.note(&overview.machine);
                self.overview = Some(*overview);
            }
            Event::Began(task) => {
                if !self.running.contains(&task) {
                    self.running.push(task);
                }
            }
            Event::Ended(task, outcome) => self.ended(&task, outcome),
            Event::Settings(settings) => self.settings = settings,
            _ => {}
        }
        Vec::new()
    }

    fn ended(&mut self, task: &Task, _outcome: Outcome) {
        if let Some(place) = self.running.iter().position(|other| other == task) {
            self.running.remove(place);
        }
    }

    /// Somebody pressed a button of a project.
    pub fn act_on_project(&mut self, key: &str, action: Action) -> Vec<Effect> {
        let Some(id) = self.project_id(key) else { return Vec::new() };
        match action {
            Action::Start => self.begin(Task::Start { id, take_port: false }),
            Action::Wake => self.begin(Task::Wake(id)),
            Action::Sleep => self.begin(Task::Sleep(id)),
            Action::Stop => self.begin(Task::Stop { id, how: Stop::Gently }),
            Action::Restart => self.begin(Task::Restart(id)),
            Action::ForceStop => self.begin(Task::Stop { id, how: Stop::Now }),
            Action::Open => {
                let port =
                    self.view_of(&id).and_then(|view| view.ports.first().copied().or(view.project.port));
                port.map(|port| Effect::Ask(Request::OpenPage(port))).into_iter().collect()
            }
            Action::OpenFolder => {
                let dir = self.view_of(&id).map(|view| view.project.dir.clone());
                dir.map(|dir| Effect::Ask(Request::OpenFolder(dir))).into_iter().collect()
            }
            Action::OpenLog | Action::Edit | Action::Save => Vec::new(),
        }
    }

    /// Somebody pressed a button of a dev server outside Kennel.
    pub fn act_on_server(&mut self, key: &str, action: Action) -> Vec<Effect> {
        let Some(key) = self.stray(key).map(|stray| stray.key) else { return Vec::new() };
        match action {
            Action::Stop => self.begin(Task::StopStrays(vec![key])),
            _ => Vec::new(),
        }
    }

    /// Somebody wants to stop everything that was left running.
    pub fn stop_all_left_running(&mut self) -> Vec<Effect> {
        let keys: Vec<ProcessKey> = self.strays(true).map(|stray| stray.key).collect();
        if keys.is_empty() { Vec::new() } else { self.begin(Task::StopStrays(keys)) }
    }

    /// Somebody moved the switch for the icon in the panel.
    pub fn toggle_panel_icon(&mut self) -> Vec<Effect> {
        self.settings.tray_icon = !self.settings.tray_icon;
        vec![Effect::Ask(Request::SetSettings(self.settings.clone()))]
    }

    /// Ask for a task. Its row is busy from now on, and pressing the button twice asks only once.
    fn begin(&mut self, task: Task) -> Vec<Effect> {
        if self.running.contains(&task) {
            return Vec::new();
        }
        self.running.push(task.clone());
        vec![Effect::Ask(Request::Do(task))]
    }

    fn project_id(&self, key: &str) -> Option<ProjectId> {
        let overview = self.overview.as_ref()?;
        overview.projects.iter().map(|view| &view.project.id).find(|id| id.as_str() == key).cloned()
    }

    fn view_of(&self, id: &ProjectId) -> Option<&kennel_core::ProjectView> {
        self.overview.as_ref()?.projects.iter().find(|view| view.project.id == *id)
    }

    fn stray(&self, key: &str) -> Option<&Stray> {
        self.overview.as_ref()?.strays.iter().find(|stray| entries::stray_key(stray.key) == key)
    }

    /// Dev servers that are not shown as a project.
    fn strays(&self, left_running: bool) -> impl Iterator<Item = &Stray> {
        self.overview
            .iter()
            .flat_map(|overview| &overview.strays)
            .filter(move |stray| stray.saved_as.is_none() && stray.left_running == left_running)
    }

    /// What to draw now.
    pub fn view(&self) -> View {
        let Some(overview) = &self.overview else {
            return View {
                headline: "Looking at your laptop…".to_owned(),
                panel_icon: self.settings.tray_icon,
                ..View::default()
            };
        };
        let left_running = entries::strays(self.strays(true), &self.running, overview.taken_at);
        View {
            headline: overview.headline.text.clone(),
            mood: match overview.headline.mood {
                Mood::Calm => ui::Mood::Calm,
                Mood::Watch => ui::Mood::Watch,
                Mood::Strained => ui::Mood::Strained,
            },
            readings: readings(&overview.machine, &self.history),
            projects: entries::projects(overview, &self.running, &self.home),
            stop_all: match left_running.len() {
                0 | 1 => String::new(),
                2 => "Stop both".to_owned(),
                count => format!("Stop all {count}"),
            },
            left_running,
            others: entries::strays(self.strays(false), &self.running, overview.taken_at),
            ports: ports(overview),
            memory: memory(&overview.groups, &overview.machine, self.width),
            panel_icon: self.settings.tray_icon,
        }
    }
}

#[cfg(test)]
mod tests {
    use kennel_core::testing::{HOME, demo_overview, port};

    use super::*;

    fn state() -> State {
        let mut state = State { width: 948.0, ..State::new(HOME.into()) };
        state.hear(Event::Looked(Box::new(demo_overview())));
        state
    }

    fn id(name: &str) -> ProjectId {
        ProjectId::from_name(name)
    }

    fn ask(task: Task) -> Vec<Effect> {
        vec![Effect::Ask(Request::Do(task))]
    }

    #[test]
    fn every_button_asks_for_one_thing() {
        let mut state = state();
        assert_eq!(
            state.act_on_project("payrollx-server", Action::Start),
            ask(Task::Start { id: id("payrollx-server"), take_port: false })
        );
        assert_eq!(state.act_on_project("ledgerly", Action::Sleep), ask(Task::Sleep(id("ledgerly"))));
        assert_eq!(state.act_on_project("portfolio", Action::Wake), ask(Task::Wake(id("portfolio"))));
        assert_eq!(
            state.act_on_project("ledgerly", Action::Open),
            [Effect::Ask(Request::OpenPage(port(3000)))]
        );
        assert_eq!(state.act_on_project("gone", Action::Start), []);
    }

    #[test]
    fn a_task_is_asked_for_once_and_its_row_is_busy_until_it_ends() {
        let mut state = state();
        let task = Task::Stop { id: id("ledgerly"), how: Stop::Gently };
        assert_eq!(state.act_on_project("ledgerly", Action::Stop), ask(task.clone()));
        assert_eq!(state.act_on_project("ledgerly", Action::Stop), []);
        state.hear(Event::Began(task.clone()));
        assert!(state.view().projects[0].busy);
        state.hear(Event::Ended(task, Outcome::Done(None)));
        assert!(!state.view().projects[0].busy);
    }

    #[test]
    fn stops_everything_that_was_left_running_with_one_button() {
        let mut state = state();
        let keys: Vec<_> = demo_overview().strays.iter().map(|stray| stray.key).collect();
        assert_eq!(state.view().stop_all, "Stop both");
        assert_eq!(
            state.act_on_server(&entries::stray_key(keys[0]), Action::Stop),
            ask(Task::StopStrays(vec![keys[0]]))
        );
        assert_eq!(state.stop_all_left_running(), ask(Task::StopStrays(keys)));
    }

    #[test]
    fn the_switch_moves_at_once_and_is_saved() {
        let mut state = state();
        let on = Settings { tray_icon: true };
        assert_eq!(state.toggle_panel_icon(), [Effect::Ask(Request::SetSettings(on))]);
        assert!(state.view().panel_icon);
        state.hear(Event::Settings(Settings { tray_icon: false }));
        assert!(!state.view().panel_icon);
    }

    #[test]
    fn a_saved_dev_server_is_shown_only_as_its_project() {
        let mut overview = demo_overview();
        overview.strays[0].saved_as = Some(id("ledgerly"));
        overview.strays[1].left_running = false;
        let mut state = state();
        state.hear(Event::Looked(Box::new(overview)));
        let view = state.view();
        assert_eq!((view.left_running.len(), view.others.len(), view.stop_all.as_str()), (0, 1, ""));
    }
}
