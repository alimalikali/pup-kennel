//! Connects the Slint window with what the window knows.

use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::{Rc, Weak},
    sync::mpsc::Sender,
};

use slint::{ComponentHandle as _, PlatformError, SharedString};

use super::{
    desktop, fonts,
    form::Form,
    list::List,
    panel::Panel,
    state::{Effect, State, View},
};
use crate::{
    messages::{Event, Request},
    ui::{
        AppItem, AppWindow, Chart, Entry, FormView, Found, MemoryPart, Opened, PortItem, Question, Reading,
        StartupItem, Theme, Trouble,
    },
};

/// Something people do in the window, as a change of what it knows.
macro_rules! on {
    ($screen:ident, |$($argument:ident),*| $change:expr) => {{
        let screen = Rc::downgrade($screen);
        move |$($argument),*| {
            if let Some(screen) = screen.upgrade() {
                screen.did($change);
            }
        }
    }};
    ($screen:ident, || $change:expr) => { on!($screen, | | $change) };
}

/// The window and its state.
pub struct Screen {
    pub app: AppWindow,
    state: RefCell<State>,
    lists: Lists,
    requests: RefCell<Option<Sender<Request>>>,
    panel: Panel,
    /// The desktop's folder dialog is open, and the keyboard goes there.
    has_dialog: Cell<bool>,
    /// The way to itself, for what goes on after a call has returned.
    this: Weak<Self>,
}

struct Lists {
    charts: List<Chart>,
    readings: List<Reading>,
    projects: List<Entry>,
    awake: List<Entry>,
    left_running: List<Entry>,
    others: List<Entry>,
    ports: List<PortItem>,
    apps: List<AppItem>,
    startup: List<StartupItem>,
    memory: List<MemoryPart>,
    answers: List<Found>,
    form_commands: List<SharedString>,
    sleep_choices: List<SharedString>,
}

impl Screen {
    /// Make the window, still hidden and empty.
    pub fn new(home: PathBuf) -> Result<Rc<Self>, PlatformError> {
        let app = AppWindow::new()?;
        let lists = Lists {
            charts: List::new(),
            readings: List::new(),
            projects: List::new(),
            awake: List::new(),
            left_running: List::new(),
            others: List::new(),
            ports: List::new(),
            apps: List::new(),
            startup: List::new(),
            memory: List::new(),
            answers: List::new(),
            form_commands: List::new(),
            sleep_choices: List::new(),
        };
        app.set_readings(lists.readings.model());
        app.set_charts(lists.charts.model());
        app.set_projects(lists.projects.model());
        app.set_awake(lists.awake.model());
        app.set_apps(lists.apps.model());
        app.set_startup(lists.startup.model());
        app.set_left_running(lists.left_running.model());
        app.set_others(lists.others.model());
        app.set_ports(lists.ports.model());
        app.set_memory(lists.memory.model());
        app.set_answers(lists.answers.model());
        app.set_form_commands(lists.form_commands.model());
        app.set_sleep_choices(lists.sleep_choices.model());
        app.set_version(env!("CARGO_PKG_VERSION").into());
        let screen = Rc::new_cyclic(|this| Self {
            app,
            state: RefCell::new(State::new(home)),
            lists,
            requests: RefCell::new(None),
            panel: Panel::default(),
            has_dialog: Cell::new(false),
            this: this.clone(),
        });
        screen.connect();
        Ok(screen)
    }

    /// Where requests go from now on.
    pub fn send_to(&self, requests: Sender<Request>) {
        *self.requests.borrow_mut() = Some(requests);
    }

    /// The worker ends when it did what it was asked for until now.
    pub fn ask_no_more(&self) {
        self.requests.take();
    }

    /// Take in what the worker says, without drawing it yet.
    pub fn hear(&self, event: Event) {
        if matches!(event, Event::Picked(_) | Event::NoFolderDialog) {
            self.has_dialog.set(false);
        }
        self.change(|state| state.hear(event));
    }

    /// Tell the worker whether somebody looks at the window.
    pub fn look_around(&self) {
        let window = self.app.window();
        let is_hidden = !window.is_visible() || window.is_minimized();
        let has_focus = desktop::has_focus(&self.app);
        self.change(|state| state.is_seen(has_focus, is_hidden));
    }

    /// Put the window in front of the others, wherever it was.
    pub fn come_forward(&self) {
        // It fails only when the connection to the screen is lost, and then the app ends anyway.
        let _ = desktop::raise(&self.app, self.has_dialog.get());
        self.look_around();
    }

    /// Somebody closed the window. With an icon in the panel the app stays and only hides.
    pub fn closed(&self) {
        if !self.state.borrow().stays() {
            return desktop::quit();
        }
        self.later(|screen| async move {
            screen.look_around();
            if !screen.panel.hang_up(&screen).await {
                desktop::quit();
            }
        });
    }

    /// Do something that has to wait, while the window goes on.
    fn later<F: Future<Output = ()> + 'static>(&self, work: impl FnOnce(Rc<Self>) -> F) {
        if let Some(screen) = self.this.upgrade() {
            // It fails only when there is no event loop, and then nobody waits for it.
            let _ = slint::spawn_local(work(screen));
        }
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
            charts,
            readings,
            projects,
            awake,
            opened,
            left_running,
            stop_all,
            others,
            ports,
            apps,
            startup,
            question,
            memory,
            typed,
            answers,
            done,
            trouble,
            form,
            form_texts,
            form_commands,
            sleep_choices,
            ..
        } = view;
        self.app.set_headline(headline.into());
        self.app.set_mood(mood);
        self.app.set_page(view.page);
        self.app.set_port_filter(view.port_filter);
        let [all, own, exposed] = view.port_counts.map(|count| i32::try_from(count).unwrap_or(i32::MAX));
        self.app.set_all_ports(all);
        self.app.set_own_ports(own);
        self.app.set_exposed_ports(exposed);
        self.app.set_by_processor(view.by_processor);
        self.app.set_warnings(view.warnings);
        self.draw_question(question);
        self.lists.charts.show(charts, |chart| chart.name.clone());
        self.lists.awake.show(awake, |entry| entry.key.clone());
        self.lists.apps.show(apps, |item| item.key.clone());
        self.lists.startup.show(startup, |item| item.id.clone());
        self.app.set_panel_icon(view.panel_icon);
        self.app.set_about(view.about);
        self.draw_panel(view.panel_icon);
        self.lists.readings.show(readings, |reading| reading.name.clone());
        self.app.set_no_projects(view.no_projects);
        self.lists.projects.show(projects, |entry| entry.key.clone());
        self.draw_opened(opened);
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
        self.app.set_done(done.0.into());
        self.app.set_done_count(done.1);
        self.draw_trouble(trouble);
        self.draw_form(form, form_texts);
        let texts = |texts: Vec<String>| texts.into_iter().map(SharedString::from).collect();
        self.lists.form_commands.show(texts(form_commands), SharedString::clone);
        self.lists.sleep_choices.show(texts(sleep_choices), SharedString::clone);
    }

    fn draw_panel(&self, is_wanted: bool) {
        // Not before the window is there, because hanging up the icon takes a moment.
        if self.app.window().is_visible() && self.panel.want(is_wanted) {
            self.later(|screen| async move {
                screen.panel.hang_up(&screen).await;
            });
        }
    }

    fn draw_opened(&self, opened: Opened) {
        if !opened.output.is_empty() {
            self.find_code_font();
        }
        self.app.set_opened(opened);
    }

    fn draw_trouble(&self, trouble: Trouble) {
        if !trouble.output.is_empty() {
            self.find_code_font();
        }
        self.app.set_trouble(trouble);
    }

    fn draw_question(&self, question: Question) {
        if !question.command.is_empty() {
            self.find_code_font();
        }
        self.app.set_question(question);
    }

    /// Look for the font for code once it is needed, because it takes a moment.
    fn find_code_font(&self) {
        let theme = self.app.global::<Theme<'_>>();
        if theme.get_code_font().is_empty()
            && let Some(name) = fonts::monospace()
        {
            theme.set_code_font(name.into());
        }
    }

    fn draw_form(&self, form: FormView, texts: [String; 4]) {
        let app = &self.app;
        let [folder, name, command, port] = texts;
        // Setting a text moves the cursor in it, so only texts that differ are set.
        if app.get_form_folder() != folder.as_str() {
            app.set_form_folder(folder.into());
        }
        if app.get_form_name() != name.as_str() {
            app.set_form_name(name.into());
        }
        if app.get_form_command() != command.as_str() {
            app.set_form_command(command.into());
        }
        if app.get_form_port() != port.as_str() {
            app.set_form_port(port.into());
        }
        app.set_form(form);
    }

    fn change(&self, change: impl FnOnce(&mut State) -> Vec<Effect>) {
        // The state is free again before the effects run, because they may lead back here.
        let effects = change(&mut self.state.borrow_mut());
        for effect in effects {
            match effect {
                Effect::Ask(request) => self.ask(request),
                Effect::Copy(text) => self.app.invoke_copy(text.into()),
                Effect::ComeForward => self.come_forward(),
                Effect::LookForPanel => self.later(|screen| async move {
                    if !screen.panel.hang_up(&screen).await {
                        screen.did(State::has_no_panel);
                    }
                }),
                Effect::PickFolder => {
                    self.has_dialog.set(true);
                    self.ask(Request::PickFolder(desktop::name(&self.app)));
                }
            }
        }
    }

    fn ask(&self, request: Request) {
        if let Some(requests) = &*self.requests.borrow() {
            // The worker is gone only when the app is about to end.
            let _ = requests.send(request);
        }
    }

    /// Something was clicked or typed.
    pub fn did(&self, change: impl FnOnce(&mut State) -> Vec<Effect>) {
        self.change(change);
        self.draw();
    }

    fn connect(self: &Rc<Self>) {
        let app = &self.app;
        let screen = Rc::downgrade(self);
        app.on_resized(move || {
            if let Some(screen) = screen.upgrade() {
                screen.draw();
            }
        });
        app.on_act_on_project(on!(self, |key, action| |state| state.act_on_project(&key, action)));
        app.on_toggle_project(on!(self, |key| |state| state.toggle_project(&key)));
        app.on_act_on_server(on!(self, |key, action| |state| state.act_on_server(&key, action)));
        app.on_stop_all_left_running(on!(self, || State::stop_all_left_running));
        app.on_toggle_panel_icon(on!(self, || State::toggle_panel_icon));

        app.on_go_to(on!(self, |page| |state| state.go_to(page)));
        app.on_act_on_port(on!(self, |port, action| |state| state.act_on_port(&port, action)));
        app.on_filter_ports(on!(self, |filter| |state| state.filter_ports(filter)));
        app.on_quit_app(on!(self, |name, is_forced| |state| state.quit_app(&name, is_forced)));
        app.on_sort_apps(on!(self, |by_processor| |state| state.sort_apps(by_processor)));
        app.on_switch_startup(on!(self, |id| |state| state.switch_startup(&id)));
        app.on_toggle_warnings(on!(self, || State::toggle_warnings));
        app.on_answer_question(on!(self, |is_yes| |state| state.answer(is_yes)));

        app.on_look_for(on!(self, |text| |state| state.look_for(&text)));
        app.on_step_answer(on!(self, |by| |state| state.step_answer(by)));
        app.on_select_answer(on!(self, |index| |state| state.select_answer(place(index))));
        app.on_press_answer(on!(self, |index| |state| state.press_answer(place(index))));
        app.on_act_on_answer(on!(self, |index, action| |state| state.act_on_answer(place(index), action)));

        app.on_show_about(on!(self, || State::show_about));
        app.on_close_about(on!(self, || State::close_about));
        app.on_is_said(on!(self, || State::is_said));
        app.on_take_offer(on!(self, || State::take_offer));
        app.on_close_trouble(on!(self, || State::close_trouble));

        app.on_add_folder(on!(self, || State::add_folder));
        app.on_type_in_form(on!(self, |line, text| |state| state.with_form(|form| form.type_in(line, &text))));
        app.on_look_into_folder(on!(self, || |state| state.with_form(Form::look_into_folder)));
        app.on_choose_folder(on!(self, || |_| vec![Effect::PickFolder]));
        app.on_choose_sleep(
            on!(self, |index| |state| state.with_form(|form| form.choose_sleep(place(index))))
        );
        app.on_save_form(on!(self, || |state| state.with_form(Form::save)));
        app.on_close_form(on!(self, || State::close_form));
        app.on_remove_project(on!(self, || |state| state.with_form(Form::remove)));
        app.on_keep_project(on!(self, || |state| state.with_form(Form::keep)));
    }
}

/// A place in a list as Rust counts it.
fn place(index: i32) -> usize {
    usize::try_from(index).unwrap_or(usize::MAX)
}
