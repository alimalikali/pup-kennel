//! Connects the Slint window with what the window knows.

use std::{cell::RefCell, path::PathBuf, rc::Rc, sync::mpsc::Sender};

use slint::{ComponentHandle as _, PlatformError};

use super::{
    desktop,
    list::List,
    state::{Effect, State, View},
};
use crate::{
    messages::{Event, Request},
    ui::{AppWindow, Entry, Found, MemoryPart, PortItem, Reading},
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
    answers: List<Found>,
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
            answers: List::new(),
        };
        app.set_readings(lists.readings.model());
        app.set_projects(lists.projects.model());
        app.set_left_running(lists.left_running.model());
        app.set_others(lists.others.model());
        app.set_ports(lists.ports.model());
        app.set_memory(lists.memory.model());
        app.set_answers(lists.answers.model());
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

    /// Tell the worker whether somebody looks at the window.
    pub fn look_around(&self) {
        let window = self.app.window();
        let is_hidden = !window.is_visible() || window.is_minimized();
        let has_focus = desktop::has_focus(&self.app);
        self.change(|state| state.is_seen(has_focus, is_hidden));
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
            headline,
            mood,
            readings,
            projects,
            left_running,
            stop_all,
            others,
            ports,
            memory,
            typed,
            answers,
            ..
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
        if self.app.get_typed() != typed.as_str() {
            self.app.invoke_type_in_search(typed.into());
        }
        self.lists.answers.show(answers, |answer| answer.title.clone());
        self.app.set_selected_answer(i32::try_from(view.selected_answer).unwrap_or_default());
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
                Effect::Copy(text) => self.app.invoke_copy(text.into()),
                Effect::ComeForward => desktop::raise(&self.app),
            }
        }
    }

    /// Something was clicked or typed.
    pub fn did(&self, change: impl FnOnce(&mut State) -> Vec<Effect>) {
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
        app.on_toggle_panel_icon({
            let with = with.clone();
            move || with(&|screen| screen.did(State::toggle_panel_icon))
        });
        app.on_pick_port({
            let with = with.clone();
            move |port| with(&|screen| screen.did(|state| state.look_for(&port)))
        });
        app.on_look_for({
            let with = with.clone();
            move |text| with(&|screen| screen.did(|state| state.look_for(&text)))
        });
        app.on_step_answer({
            let with = with.clone();
            move |by| with(&|screen| screen.did(|state| state.step_answer(by)))
        });
        app.on_select_answer({
            let with = with.clone();
            move |index| with(&|screen| screen.did(|state| state.select_answer(place(index))))
        });
        app.on_press_answer({
            let with = with.clone();
            move |index| with(&|screen| screen.did(|state| state.press_answer(place(index))))
        });
        app.on_act_on_answer(move |index, action| {
            with(&|screen| screen.did(|state| state.act_on_answer(place(index), action)));
        });
    }
}

/// A place in a list as Rust counts it.
fn place(index: i32) -> usize {
    usize::try_from(index).unwrap_or(usize::MAX)
}
