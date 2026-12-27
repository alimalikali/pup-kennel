//! Connects the Slint window with what the window knows.

use std::{cell::RefCell, path::PathBuf, rc::Rc, sync::mpsc::Sender};

use slint::PlatformError;

use super::{
    list::List,
    state::{Effect, State, View},
};
use crate::{
    messages::{Event, Request},
    ui::{AppWindow, Entry, MemoryPart, PortItem, Reading},
};

/// The window and its state.
pub struct Screen {
    pub app: AppWindow,
    state: RefCell<State>,
    lists: Lists,
    requests: RefCell<Option<Sender<Request>>>,
}

struct Lists {
    readings: List<Reading>,
    projects: List<Entry>,
    left_running: List<Entry>,
    others: List<Entry>,
    ports: List<PortItem>,
    memory: List<MemoryPart>,
}

impl Screen {
    /// Make the window, still hidden and empty.
    pub fn new(home: PathBuf) -> Result<Rc<Self>, PlatformError> {
        let app = AppWindow::new()?;
        let lists = Lists {
            readings: List::new(),
            projects: List::new(),
            left_running: List::new(),
            others: List::new(),
            ports: List::new(),
            memory: List::new(),
        };
        app.set_readings(lists.readings.model());
        app.set_projects(lists.projects.model());
        app.set_left_running(lists.left_running.model());
        app.set_others(lists.others.model());
        app.set_ports(lists.ports.model());
        app.set_memory(lists.memory.model());
        let screen =
            Rc::new(Self { app, state: RefCell::new(State::new(home)), lists, requests: RefCell::new(None) });
        screen.connect();
        Ok(screen)
    }

    /// Where requests go from now on.
    pub fn send_to(&self, requests: Sender<Request>) {
        *self.requests.borrow_mut() = Some(requests);
    }

    /// Take in what the worker says, without drawing it yet.
    pub fn hear(&self, event: Event) {
        self.change(|state| state.hear(event));
    }

    pub fn has_looked(&self) -> bool {
        self.state.borrow().has_looked()
    }

    /// Bring the window up to date.
    pub fn draw(&self) {
        let view = {
            let mut state = self.state.borrow_mut();
            state.width = self.app.get_page_width();
            state.view()
        };
        let View {
            headline, mood, readings, projects, left_running, stop_all, others, ports, memory, ..
        } = view;
        self.app.set_headline(headline.into());
        self.app.set_mood(mood);
        self.app.set_panel_icon(view.panel_icon);
        self.lists.readings.show(readings, |reading| reading.name.clone());
        self.app.set_no_projects(projects.is_empty() && self.has_looked());
        self.lists.projects.show(projects, |entry| entry.key.clone());
        self.lists.left_running.show(left_running, |entry| entry.key.clone());
        self.app.set_stop_all(stop_all.into());
        self.lists.others.show(others, |entry| entry.key.clone());
        self.lists.ports.show(ports, |item| (item.port.clone(), item.holder.clone()));
        self.lists.memory.show(memory, |part| part.name.clone());
    }

    fn change(&self, change: impl FnOnce(&mut State) -> Vec<Effect>) {
        // The state is free again before the effects run, because they may lead back here.
        let effects = change(&mut self.state.borrow_mut());
        for effect in effects {
            match effect {
                Effect::Ask(request) => {
                    if let Some(requests) = &*self.requests.borrow() {
                        // The worker is gone only when the app is about to end.
                        let _ = requests.send(request);
                    }
                }
            }
        }
    }

    /// Something was clicked or typed.
    fn did(&self, change: impl FnOnce(&mut State) -> Vec<Effect>) {
        self.change(change);
        self.draw();
    }

    fn connect(self: &Rc<Self>) {
        let app = &self.app;
        let screen: std::rc::Weak<Self> = Rc::downgrade(self);
        let with = move |act: &dyn Fn(&Self)| {
            if let Some(screen) = screen.upgrade() {
                act(&screen);
            }
        };
        app.on_resized({
            let with = with.clone();
            move || with(&|screen| screen.draw())
        });
        app.on_act_on_project({
            let with = with.clone();
            move |key, action| with(&|screen| screen.did(|state| state.act_on_project(&key, action)))
        });
        app.on_act_on_server({
            let with = with.clone();
            move |key, action| with(&|screen| screen.did(|state| state.act_on_server(&key, action)))
        });
        app.on_stop_all_left_running({
            let with = with.clone();
            move || with(&|screen| screen.did(State::stop_all_left_running))
        });
        app.on_toggle_panel_icon(move || with(&|screen| screen.did(State::toggle_panel_icon)));
    }
}
