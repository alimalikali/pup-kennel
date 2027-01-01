//! What the window knows, and what follows from an event or a click. Nothing in here draws or waits.

use std::path::PathBuf;

use kennel_core::{
    Mood, Overview, ProcessKey, ProjectId, Stray, autostart::StartupProgram, store::Settings, traits::Stop,
};

use super::{form::Form, notices::Notices, search::SearchBox};
use crate::{
    messages::{Event, Offer, Outcome, Pace, Request, Task},
    present::{
        apps::apps,
        entries,
        memory::memory,
        ports::{self, ports},
        question::{Question, Then},
        readings::{History, charts, readings},
        search::{Does, answers},
        sentence::sentence,
    },
    ui::{
        self, Action, AppItem, Chart, Entry, Field, FormView, Found, MemoryPart, Opened, Page, PortFilter,
        PortItem, Reading, StartupItem, Trouble,
    },
};

/// What the window should do after something happened.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// Ask the worker for something.
    Ask(Request),
    /// Put this into the clipboard.
    Copy(String),
    /// Put the window in front of the others.
    ComeForward,
    /// Find out whether the desktop has a place for the icon in its panel.
    LookForPanel,
    /// Open the desktop's folder dialog in front of the window.
    PickFolder,
}

/// Everything the window shows, ready to be drawn.
#[derive(Debug, Default, PartialEq)]
#[expect(clippy::struct_excessive_bools, reason = "each one is a thing to draw")]
pub struct View {
    pub headline: String,
    pub mood: ui::Mood,
    pub page: Page,
    pub charts: Vec<Chart>,
    pub readings: Vec<Reading>,
    pub projects: Vec<Entry>,
    /// The projects that run, for the overview.
    pub awake: Vec<Entry>,
    /// Nothing is saved yet, so the window says how to begin.
    pub no_projects: bool,
    pub opened: Opened,
    pub left_running: Vec<Entry>,
    pub stop_all: String,
    pub others: Vec<Entry>,
    pub ports: Vec<PortItem>,
    pub port_filter: PortFilter,
    /// How many ports there are, how many of projects and dev servers, and how many others can reach.
    pub port_counts: [usize; 3],
    pub apps: Vec<AppItem>,
    pub by_processor: bool,
    pub startup: Vec<StartupItem>,
    pub memory: Vec<MemoryPart>,
    pub panel_icon: bool,
    pub warnings: bool,
    /// What waits for a yes or a no. Empty when nothing does.
    pub question: ui::Question,
    pub typed: String,
    pub answers: Vec<Found>,
    pub selected_answer: usize,
    /// What was done, and how often something was done.
    pub done: (String, i32),
    pub about: bool,
    pub trouble: Trouble,
    pub form: FormView,
    /// The texts in the form, which people change themselves.
    pub form_texts: [String; 4],
    pub form_commands: Vec<String>,
    pub sleep_choices: Vec<String>,
}

/// What the window knows.
#[derive(Debug, Default)]
pub struct State {
    home: PathBuf,
    /// Room for the memory bar.
    pub width: f32,
    overview: Option<Overview>,
    /// The file of the saved projects can't be read now.
    has_mistake: bool,
    history: History,
    /// Tasks that were asked for and have not ended.
    running: Vec<Task>,
    /// Starts that still waited for their project when somebody stopped it. Their end is no news.
    overtaken: Vec<Task>,
    settings: Settings,
    search: SearchBox,
    form: Option<Form>,
    page: Page,
    port_filter: PortFilter,
    by_processor: bool,
    startup: Vec<StartupProgram>,
    question: Option<Question>,
    /// Whether the text about the app is shown.
    about: bool,
    notices: Notices,
    /// The project whose row is open, and what it printed last.
    open: Option<ProjectId>,
    log: Vec<String>,
    /// What the worker was told last.
    pace: Option<Pace>,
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
        let mut effects = Vec::new();
        match event {
            Event::Looked(overview) => {
                self.history.note(&overview.machine);
                self.notices.looked(None);
                self.overview = Some(*overview);
                if self.open.as_ref().is_some_and(|id| self.view_of(id).is_none()) {
                    effects = self.close_row();
                }
            }
            Event::Log(id, lines) => {
                if self.open.as_ref() == Some(&id) {
                    self.log = lines;
                }
            }
            Event::LookFailed(problem) => self.notices.looked(Some(&problem)),
            Event::Mistake(mistake) => {
                self.notices.mistaken(mistake.as_deref());
                self.has_mistake = mistake.is_some();
            }
            Event::Began(task) => {
                if !self.running.contains(&task) {
                    self.running.push(task);
                }
            }
            Event::Ended(task, outcome) => self.ended(&task, &outcome),
            Event::Suggested(dir, suggestion) => {
                if let Some(form) = &mut self.form {
                    form.suggested(&dir, suggestion);
                }
            }
            Event::Picked(Some(dir)) => effects = self.with_form(|form| form.picked(dir)),
            Event::NoFolderDialog => effects = self.with_form(Form::has_no_dialog),
            Event::Startup(programs) => self.startup = programs,
            Event::Settings(settings) => self.settings = settings,
            Event::Problem(problem) => self.notices.warn(&problem),
            Event::Show => effects.push(Effect::ComeForward),
            Event::Picked(None) => {}
        }
        self.find_answers();
        effects
    }

    /// The window got or lost the focus, or it was hidden or shown.
    pub fn is_seen(&mut self, has_focus: bool, is_hidden: bool) -> Vec<Effect> {
        let pace = match (is_hidden, has_focus) {
            (true, _) => Pace::Paused,
            (false, true) => Pace::Watching,
            (false, false) => Pace::Background,
        };
        if self.pace.replace(pace) == Some(pace) {
            Vec::new()
        } else {
            vec![Effect::Ask(Request::Pace(pace))]
        }
    }

    /// Somebody pressed Esc: close what is open, one thing at a time.
    pub fn escape(&mut self) -> Vec<Effect> {
        if self.question.is_some() {
            return self.answer(false);
        }
        if self.about {
            return self.close_about();
        }
        if self.form.is_some() {
            return self.close_form();
        }
        if !self.search.typed().is_empty() {
            return self.look_for("");
        }
        if self.notices.close() { Vec::new() } else { self.close_row() }
    }

    /// Somebody wants to see another page.
    pub fn go_to(&mut self, page: Page) -> Vec<Effect> {
        if self.page == page {
            return Vec::new();
        }
        self.page = page;
        let mut effects = self.close_row();
        if page == Page::Laptop {
            effects.push(Effect::Ask(Request::ListStartup));
        }
        effects
    }

    /// Do a task, and ask first if it can do harm.
    fn ask_or_begin(&mut self, task: Task) -> Vec<Effect> {
        match self.overview.as_ref().and_then(|overview| Question::before(&task, overview)) {
            Some(question) => {
                self.question = Some(question);
                Vec::new()
            }
            None => self.begin(task),
        }
    }

    /// Somebody said yes or no.
    pub fn answer(&mut self, is_yes: bool) -> Vec<Effect> {
        match self.question.take().filter(|_| is_yes).map(|question| question.then) {
            Some(Then::Do(task)) => self.begin(task),
            Some(Then::Copy(command)) => self.copy(command),
            None => Vec::new(),
        }
    }

    /// Somebody pressed a button of an app.
    pub fn quit_app(&mut self, name: &str, is_forced: bool) -> Vec<Effect> {
        let how = if is_forced { Stop::Now } else { Stop::Gently };
        self.ask_or_begin(Task::QuitApp { name: name.to_owned(), how })
    }

    /// Somebody pressed a button of a port.
    pub fn act_on_port(&mut self, port: &str, action: Action) -> Vec<Effect> {
        let Ok(port) = port.parse() else { return Vec::new() };
        match action {
            Action::Open => vec![Effect::Ask(Request::OpenPage(port))],
            Action::Stop => self.ask_or_begin(Task::ClosePort { port, sure: false }),
            _ => Vec::new(),
        }
    }

    pub fn filter_ports(&mut self, filter: PortFilter) -> Vec<Effect> {
        self.port_filter = filter;
        Vec::new()
    }

    pub fn sort_apps(&mut self, by_processor: bool) -> Vec<Effect> {
        self.by_processor = by_processor;
        Vec::new()
    }

    /// Somebody moved the switch of a program that starts at login.
    pub fn switch_startup(&mut self, id: &str) -> Vec<Effect> {
        let Some(program) = self.startup.iter().find(|program| program.id == id) else { return Vec::new() };
        let task = Task::SwitchStartup { id: id.to_owned(), is_on: !program.is_on };
        if program.is_on && program.from_system {
            self.question = Some(Question::about_startup(&program.name, task));
            return Vec::new();
        }
        self.begin(task)
    }

    /// Somebody moved the switch for messages on the desktop.
    pub fn toggle_warnings(&mut self) -> Vec<Effect> {
        self.settings.warnings = !self.settings.warnings;
        vec![Effect::Ask(Request::SetSettings(self.settings.clone()))]
    }

    pub fn show_about(&mut self) -> Vec<Effect> {
        self.about = true;
        Vec::new()
    }

    pub fn close_about(&mut self) -> Vec<Effect> {
        self.about = false;
        Vec::new()
    }

    /// Somebody wants to add a folder.
    pub fn add_folder(&mut self) -> Vec<Effect> {
        self.form = Some(Form::empty(&self.home));
        Vec::new()
    }

    pub fn close_form(&mut self) -> Vec<Effect> {
        self.form = None;
        Vec::new()
    }

    /// Somebody did something in the form.
    pub fn with_form(&mut self, change: impl FnOnce(&mut Form) -> Vec<Effect>) -> Vec<Effect> {
        self.form.as_mut().map_or_else(Vec::new, change)
    }

    fn ended(&mut self, task: &Task, outcome: &Outcome) {
        if let Some(place) = self.overtaken.iter().position(|other| other == task) {
            self.overtaken.remove(place);
            return;
        }
        if let Some(place) = self.running.iter().position(|other| other == task) {
            self.running.remove(place);
        }
        if let Some(form) = self.form.as_mut().filter(|form| form.is_waiting_for(task)) {
            if !form.ended(task, outcome) {
                // The form says itself what is wrong.
                return;
            }
            self.form = None;
        }
        self.notices.ended(task, outcome);
    }

    /// The text about what was done had its time.
    pub fn is_said(&mut self) -> Vec<Effect> {
        self.notices.is_said();
        Vec::new()
    }

    /// Somebody takes the way out of what went wrong.
    pub fn take_offer(&mut self) -> Vec<Effect> {
        match self.notices.offer().cloned() {
            Some(Offer::Instead(_, task)) => {
                self.notices.close();
                // The button already said what it does, except when work can get lost.
                if matches!(task, Task::QuitApp { .. }) { self.ask_or_begin(task) } else { self.begin(task) }
            }
            Some(Offer::Copy(command)) => self.copy(command),
            None => Vec::new(),
        }
    }

    pub fn close_trouble(&mut self) -> Vec<Effect> {
        self.notices.close();
        Vec::new()
    }

    fn copy(&mut self, text: String) -> Vec<Effect> {
        self.notices.say("Copied");
        vec![Effect::Copy(text)]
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
            Action::ForceStop => self.ask_or_begin(Task::Stop { id, how: Stop::Now }),
            Action::Open => {
                let port =
                    self.view_of(&id).and_then(|view| view.ports.first().copied().or(view.project.port));
                port.map(|port| Effect::Ask(Request::OpenPage(port))).into_iter().collect()
            }
            Action::OpenFolder => {
                let dir = self.view_of(&id).map(|view| view.project.dir.clone());
                dir.map(|dir| Effect::Ask(Request::OpenFolder(dir))).into_iter().collect()
            }
            Action::Edit => {
                let Some(view) = self.view_of(&id) else { return Vec::new() };
                let mut form = Form::for_project(&view.project, view.since.is_some(), &self.home);
                let effects = form.look_into_folder();
                self.form = Some(form);
                effects
            }
            Action::OpenLog => vec![Effect::Ask(Request::OpenLog(id))],
            Action::Save => Vec::new(),
        }
    }

    /// Somebody clicked the row of a project. Only one row is open at a time.
    pub fn toggle_project(&mut self, key: &str) -> Vec<Effect> {
        let id = self.project_id(key);
        if id.is_none() || id == self.open {
            return self.close_row();
        }
        self.log.clear();
        self.open.clone_from(&id);
        vec![Effect::Ask(Request::FollowLog(id))]
    }

    fn close_row(&mut self) -> Vec<Effect> {
        self.log.clear();
        self.open.take().map(|_| Effect::Ask(Request::FollowLog(None))).into_iter().collect()
    }

    /// Somebody pressed a button of a dev server outside Kennel.
    pub fn act_on_server(&mut self, key: &str, action: Action) -> Vec<Effect> {
        let Some(stray) = self.stray(key) else { return Vec::new() };
        match action {
            Action::Stop => {
                let key = stray.key;
                self.begin(Task::StopStrays(vec![key]))
            }
            Action::Save => {
                let mut form = Form::for_server(stray, &self.home);
                let effects = form.look_into_folder();
                self.form = Some(form);
                effects
            }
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
        let mut effects = vec![Effect::Ask(Request::SetSettings(self.settings.clone()))];
        if self.settings.tray_icon {
            effects.push(Effect::LookForPanel);
        }
        effects
    }

    /// The desktop has no place for the icon, so the switch goes back. Otherwise closing the window would
    /// leave an app behind that nobody can see.
    pub fn has_no_panel(&mut self) -> Vec<Effect> {
        if !self.settings.tray_icon {
            return Vec::new();
        }
        self.notices.warn(
            "This desktop shows no icons of apps in its panel. GNOME does with the extension AppIndicator",
        );
        self.toggle_panel_icon()
    }

    /// Whether the app stays when its window is closed.
    pub fn stays(&self) -> bool {
        self.settings.tray_icon
    }

    /// Somebody typed in the search box, or it should be empty again.
    pub fn look_for(&mut self, text: &str) -> Vec<Effect> {
        self.search.look_for(text);
        self.find_answers();
        Vec::new()
    }

    /// Somebody pressed an arrow key in the search box.
    pub fn step_answer(&mut self, by: i32) -> Vec<Effect> {
        self.search.step(by);
        self.find_answers();
        Vec::new()
    }

    /// Somebody moved the mouse to an answer.
    pub fn select_answer(&mut self, index: usize) -> Vec<Effect> {
        self.search.select(index);
        self.find_answers();
        Vec::new()
    }

    /// Somebody pressed Enter on an answer, or clicked it.
    pub fn press_answer(&mut self, index: usize) -> Vec<Effect> {
        let effects = match self.search.press(index) {
            Does::Nothing => return Vec::new(),
            Does::AskAgain(_) => {
                self.find_answers();
                return Vec::new();
            }
            Does::Type(text) => return self.look_for(&text),
            Does::Close { port, sure } => self.begin(Task::ClosePort { port, sure }),
            Does::StopServer(key) => self.begin(Task::StopStrays(vec![key])),
            Does::Copy(command) => self.copy(command),
            Does::Quit(name) => self.quit_app(&name, false),
            Does::Act(id, action) => self.act_on_project(id.as_str(), action),
        };
        self.look_for("");
        effects
    }

    /// Somebody pressed a button beside an answer.
    pub fn act_on_answer(&mut self, index: usize, action: Action) -> Vec<Effect> {
        let project = self.search.answer(index).and_then(|answer| answer.project.as_ref());
        let Some(key) = project.map(|project| project.key.clone()) else { return Vec::new() };
        let effects = self.act_on_project(&key, action);
        self.look_for("");
        effects
    }

    fn find_answers(&mut self) {
        if let Some(overview) = &self.overview {
            let (typed, asked) = (self.search.typed(), self.search.asked());
            self.search.show(answers(overview, &self.running, &self.home, typed, asked));
        }
    }

    /// Ask for a task. Its row is busy from now on, and pressing the button twice asks only once.
    fn begin(&mut self, task: Task) -> Vec<Effect> {
        if self.running.contains(&task) {
            return Vec::new();
        }
        self.notices.began(&task);
        if let Task::Stop { id, .. } | Task::Restart(id) = &task {
            let is_start = |other: &mut Task| matches!(other, Task::Start { id: started, .. } | Task::Restart(started) if started == id);
            self.overtaken.extend(self.running.extract_if(.., is_start));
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

    fn startup_item(&self, program: &StartupProgram) -> StartupItem {
        let is_switching = |task: &Task| matches!(task, Task::SwitchStartup { id, .. } if *id == program.id);
        StartupItem {
            id: program.id.as_str().into(),
            name: program.name.as_str().into(),
            about: program.about.as_str().into(),
            is_on: program.is_on,
            busy: self.running.iter().any(is_switching),
        }
    }

    /// What to draw now.
    pub fn view(&self) -> View {
        let view = View {
            page: self.page,
            port_filter: self.port_filter,
            by_processor: self.by_processor,
            startup: self.startup.iter().map(|program| self.startup_item(program)).collect(),
            question: self.question.as_ref().map(Question::view).unwrap_or_default(),
            warnings: self.settings.warnings,
            panel_icon: self.settings.tray_icon,
            typed: self.search.typed().to_owned(),
            answers: self.search.found(),
            selected_answer: self.search.selected(),
            done: (self.notices.done().0.to_owned(), self.notices.done().1),
            about: self.about,
            trouble: self.notices.trouble(),
            form: self.form.as_ref().map(Form::view).unwrap_or_default(),
            form_texts: [Field::Folder, Field::Name, Field::Command, Field::Port]
                .map(|field| self.form.as_ref().map_or("", |form| form.text(field)).to_owned()),
            form_commands: self.form.as_ref().map(Form::commands).unwrap_or_default(),
            sleep_choices: self.form.as_ref().map(Form::sleep_choices).unwrap_or_default(),
            ..View::default()
        };
        let Some(overview) = &self.overview else {
            return View { headline: "Looking at your laptop…".to_owned(), ..view };
        };
        let projects = entries::projects(overview, &self.running, &self.home);
        let left_running = entries::strays(self.strays(true), &self.running, overview.taken_at);
        View {
            headline: sentence(&overview.headline.text),
            mood: match overview.headline.mood {
                Mood::Calm => ui::Mood::Calm,
                Mood::Watch => ui::Mood::Watch,
                Mood::Strained => ui::Mood::Strained,
            },
            charts: charts(&overview.machine, &self.history),
            readings: readings(&overview.machine),
            awake: projects.iter().filter(|entry| entry.can_stop).cloned().collect(),
            projects,
            no_projects: overview.projects.is_empty() && !self.has_mistake,
            opened: self
                .open
                .as_ref()
                .and_then(|id| self.view_of(id))
                .map(|view| entries::opened(view, &self.running, &self.log))
                .unwrap_or_default(),
            stop_all: match left_running.len() {
                0 | 1 => String::new(),
                2 => "Stop both".to_owned(),
                count => format!("Stop all {count}"),
            },
            left_running,
            others: entries::strays(self.strays(false), &self.running, overview.taken_at),
            ports: ports(overview, &self.running, self.port_filter),
            port_counts: ports::counts(overview),
            apps: apps(overview, &self.running, self.by_processor),
            memory: memory(&overview.groups, &overview.machine, self.width),
            ..view
        }
    }
}

#[cfg(test)]
mod tests {
    use kennel_core::{
        HolderKind,
        testing::{HOME, demo_overview, port},
    };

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
    fn a_start_that_is_stopped_is_over_and_no_failure() {
        let mut state = state();
        let start = Task::Start { id: id("payrollx-server"), take_port: false };
        state.act_on_project("payrollx-server", Action::Start);
        state.hear(Event::Began(start.clone()));
        let mut overview = demo_overview();
        overview.projects[2].state = kennel_core::ProjectState::Starting;
        state.hear(Event::Looked(Box::new(overview)));
        let stop = Task::Stop { id: id("payrollx-server"), how: Stop::Gently };
        assert_eq!(state.act_on_project("payrollx-server", Action::Stop), ask(stop.clone()));
        assert_eq!(state.view().projects[2].lead, "Stopping…");
        let message = "It stopped right after the start".into();
        state.hear(Event::Ended(start, Outcome::Failed { message, last_lines: Vec::new(), offer: None }));
        assert_eq!(state.view().trouble.message, "");
        state.hear(Event::Ended(stop, Outcome::Done(None)));
        assert!(!state.view().projects[2].busy);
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
    fn closes_a_port_from_the_search_box() {
        let mut state = state();
        state.look_for("3000");
        assert_eq!(state.view().answers[0].title, "Close port 3000");
        assert_eq!(state.press_answer(0), ask(Task::ClosePort { port: port(3000), sure: false }));
        assert_eq!((state.view().typed.as_str(), state.view().answers.len()), ("", 0));
        assert!(state.view().projects[0].busy);

        state.look_for("5432");
        assert_eq!(state.press_answer(0), [Effect::Copy("sudo systemctl stop postgresql".into())]);
    }

    #[test]
    fn asks_again_before_it_stops_another_program() {
        let mut overview = demo_overview();
        overview.ports[0].holder.kind = HolderKind::App(ProcessKey { pid: 1, start_ticks: 1 });
        let mut state = state();
        state.hear(Event::Looked(Box::new(overview)));
        state.look_for("631");
        assert_eq!(state.press_answer(0), []);
        assert_eq!(state.view().answers[0].title, "Press Enter again to stop Printing");
        state.hear(Event::Looked(Box::new(state.overview.clone().unwrap())));
        assert_eq!(state.press_answer(0), ask(Task::ClosePort { port: port(631), sure: true }));
    }

    #[test]
    fn a_project_can_be_started_and_stopped_from_the_search_box() {
        let mut state = state();
        state.look_for("ledg");
        assert_eq!(state.press_answer(0), [Effect::Ask(Request::OpenPage(port(3000)))]);
        state.look_for("ledg");
        assert_eq!(state.act_on_answer(0, Action::Sleep), ask(Task::Sleep(id("ledgerly"))));
        assert_eq!(state.view().typed, "");
    }

    #[test]
    fn the_form_closes_when_the_project_is_saved() {
        let mut state = state();
        state.add_folder();
        state.hear(Event::Picked(Some("/srv/shop".into())));
        let effects = state.with_form(Form::save);
        let [Effect::Ask(Request::Do(task))] = &effects[..] else { panic!("{effects:?}") };
        let failed = Outcome::Failed { message: "No".into(), last_lines: Vec::new(), offer: None };
        state.hear(Event::Ended(task.clone(), failed));
        assert_eq!(state.view().form.problem, "No");
        state.with_form(Form::save);
        state.hear(Event::Ended(task.clone(), Outcome::Done(None)));
        assert!(!state.view().form.open);
    }

    #[test]
    fn takes_the_way_out_that_a_failure_offers() {
        let mut state = state();
        let start = |take_port| Task::Start { id: id("payrollx-server"), take_port };
        let failed = |offer| Outcome::Failed { message: "No".into(), last_lines: Vec::new(), offer };
        let offer = Offer::Instead("Stop debate-lab and start".into(), start(true));
        state.hear(Event::Ended(start(false), failed(Some(offer))));
        assert_eq!(state.view().trouble.offer, "Stop debate-lab and start");
        assert_eq!(state.take_offer(), ask(start(true)));
        assert_eq!(state.view().trouble.message, "");
        assert!(state.view().projects[2].busy);

        state.hear(Event::Ended(start(true), failed(Some(Offer::Copy("sudo x".into())))));
        assert_eq!(state.take_offer(), [Effect::Copy("sudo x".into())]);
        assert_eq!(state.view().done.0, "Copied");
        assert_eq!(state.view().trouble.message, "No", "it stays until somebody closes it");
        state.escape();
        assert_eq!(state.view().trouble.message, "");
    }

    #[test]
    fn follows_the_output_of_the_one_row_that_is_open() {
        let follow = |id| [Effect::Ask(Request::FollowLog(id))];
        let mut state = state();
        assert_eq!(state.toggle_project("ledgerly"), follow(Some(id("ledgerly"))));
        state.hear(Event::Log(id("portfolio"), vec!["not this".into()]));
        state.hear(Event::Log(id("ledgerly"), vec!["ready".into()]));
        assert_eq!(
            (state.view().opened.key.as_str(), state.view().opened.output.as_str()),
            ("ledgerly", "ready")
        );

        assert_eq!(state.toggle_project("portfolio"), follow(Some(id("portfolio"))));
        assert_eq!(state.view().opened.output, "", "the lines of the other project are gone");
        assert_eq!(state.toggle_project("portfolio"), follow(None));
        assert_eq!(state.view().opened, Opened::default());

        state.toggle_project("ledgerly");
        state.show_about();
        assert_eq!(state.escape(), [], "first what lies over the page");
        assert!(!state.view().about);
        assert_eq!(state.escape(), follow(None));
        assert_eq!(state.escape(), []);

        state.toggle_project("ledgerly");
        let mut overview = demo_overview();
        overview.projects.remove(0);
        assert_eq!(state.hear(Event::Looked(Box::new(overview))), follow(None), "the project was removed");
    }

    #[test]
    fn edits_a_project_and_saves_a_dev_server_in_the_same_form() {
        let mut state = state();
        let dir = demo_overview().projects[0].project.dir.clone();
        assert_eq!(state.act_on_project("ledgerly", Action::Edit), [Effect::Ask(Request::Suggest(dir))]);
        assert_eq!(state.view().form.title, "Edit Ledgerly");
        state.escape();
        assert!(!state.view().form.open);

        let stray = demo_overview().strays[1].clone();
        let effects = state.act_on_server(&entries::stray_key(stray.key), Action::Save);
        assert_eq!(effects, [Effect::Ask(Request::Suggest(stray.dir))]);
        assert_eq!(state.view().form_texts[1], "IntentLedger");
    }

    #[test]
    fn tells_the_worker_how_often_to_look_only_when_that_changes() {
        let pace = |pace| [Effect::Ask(Request::Pace(pace))];
        let mut state = state();
        assert_eq!(state.is_seen(true, false), pace(Pace::Watching));
        assert_eq!(state.is_seen(true, false), []);
        assert_eq!(state.is_seen(false, false), pace(Pace::Background));
        assert_eq!(state.is_seen(false, true), pace(Pace::Paused));
        assert_eq!(state.is_seen(true, true), []);
        assert_eq!(state.is_seen(true, false), pace(Pace::Watching));
    }

    #[test]
    fn comes_to_the_front_when_it_is_started_again() {
        assert_eq!(state().hear(Event::Show), [Effect::ComeForward]);
    }

    #[test]
    fn the_switch_moves_at_once_and_is_saved() {
        let mut state = state();
        let set =
            |tray_icon| Effect::Ask(Request::SetSettings(Settings { tray_icon, ..Settings::default() }));
        assert_eq!(state.toggle_panel_icon(), [set(true), Effect::LookForPanel]);
        assert!(state.view().panel_icon && state.stays());
        assert_eq!(state.has_no_panel(), [set(false)]);
        assert!(state.view().trouble.message.starts_with("This desktop shows no icons"));
        assert_eq!(state.has_no_panel(), []);
        state.hear(Event::Settings(Settings { tray_icon: true, ..Settings::default() }));
        state.hear(Event::Settings(Settings::default()));
        assert!(!state.view().panel_icon);
    }

    #[test]
    fn everything_works_that_needs_no_look_at_the_laptop() {
        let mut state = State::new(HOME.into());
        state.hear(Event::LookFailed("projects.toml has a mistake in it".into()));
        assert_eq!(state.view().trouble.message, "projects.toml has a mistake in it");
        state.show_about();
        state.add_folder();
        assert!(state.view().about && state.view().form.open);
        assert_eq!(state.view().headline, "Looking at your laptop…");
    }

    #[test]
    fn a_mistake_in_the_projects_file_is_told_until_it_is_repaired() {
        let mut state = state();
        state.hear(Event::Mistake(Some("line 3".into())));
        state.hear(Event::Looked(Box::new(Overview { projects: Vec::new(), ..demo_overview() })));
        assert_eq!(state.view().trouble.message, "line 3");
        assert!(!state.view().no_projects, "nobody knows");
        state.hear(Event::Mistake(None));
        assert_eq!(state.view().trouble.message, "");
        assert!(state.view().no_projects);
    }

    #[test]
    fn a_page_that_does_not_open_is_told() {
        let mut state = state();
        state.hear(Event::Problem("Could not open localhost:3000".into()));
        assert_eq!(state.view().trouble.message, "Could not open localhost:3000");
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

    #[test]
    fn nothing_dangerous_happens_without_a_yes() {
        let quit = |how| Task::QuitApp { name: "Chrome".into(), how };
        let mut state = state();
        assert_eq!(state.quit_app("Chrome", true), []);
        assert!(state.view().question.dangerous);
        assert_eq!(state.escape(), []);
        assert_eq!(state.view().question, ui::Question::default());
        assert_eq!(state.answer(true), [], "there is no question any more");

        state.quit_app("Chrome", false);
        assert_eq!(state.answer(true), ask(quit(Stop::Gently)));
        let offer = Some(Offer::Instead("Force quit".into(), quit(Stop::Now)));
        let failed = Outcome::Failed { message: "Still open".into(), last_lines: Vec::new(), offer };
        state.hear(Event::Ended(quit(Stop::Gently), failed));
        assert_eq!(state.take_offer(), [], "force is asked about, too");
        assert_eq!(state.answer(true), ask(quit(Stop::Now)));

        assert_eq!(state.act_on_project("ledgerly", Action::ForceStop), []);
        assert_eq!(state.answer(true), ask(Task::Stop { id: id("ledgerly"), how: Stop::Now }));
        assert_eq!(state.act_on_port("5432", Action::Stop), []);
        assert_eq!(state.answer(true), [Effect::Copy("sudo systemctl stop postgresql".into())]);
        assert_eq!(
            state.act_on_port("3001", Action::Stop),
            ask(Task::ClosePort { port: port(3001), sure: false })
        );
    }

    #[test]
    fn asks_before_a_part_of_the_system_no_longer_starts() {
        let program = |id: &str, is_on, from_system| StartupProgram {
            id: id.into(),
            name: id.into(),
            about: String::new(),
            is_on,
            from_system,
        };
        let switch = |id: &str, is_on| ask(Task::SwitchStartup { id: id.into(), is_on });
        let mut state = state();
        assert_eq!(state.go_to(Page::Laptop), [Effect::Ask(Request::ListStartup)]);
        let programs =
            vec![program("own", true, false), program("applet", true, true), program("off", false, true)];
        state.hear(Event::Startup(programs));
        assert_eq!(state.switch_startup("own"), switch("own", false));
        assert!(state.view().startup[0].busy);
        assert_eq!(state.switch_startup("off"), switch("off", true));
        assert_eq!(state.switch_startup("applet"), []);
        assert_eq!(state.answer(true), switch("applet", false));
    }
}
