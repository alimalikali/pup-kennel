//! The whole window without a screen: keys and clicks go in, requests come out.

use std::{
    rc::Rc,
    sync::mpsc::{Receiver, channel},
    thread::sleep,
    time::Duration,
};

use kennel_core::{
    Draft, Overview, ProjectId, ProjectState,
    detect::Suggestion,
    testing::{HOME, demo_overview, port},
    traits::Stop,
};
use slint::{
    ComponentHandle as _, LogicalPosition, PhysicalSize, PlatformError, SharedString,
    platform::{
        Key, Platform, PointerEventButton, WindowAdapter, WindowEvent,
        software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
    },
};

use super::{screen::Screen, state::State};
use crate::{
    messages::{Event, Outcome, Request, Task},
    ui::Page,
};

/// A platform with one window that lives only in memory. Every test has its own thread and so its own.
struct Headless(Rc<MinimalSoftwareWindow>);

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.0.clone())
    }
}

/// Stops of the Tab key from the start to the first one on a page: the search box and the way to five pages.
const TO_THE_PAGE: usize = 6;

/// Somebody who uses the window.
struct Person {
    screen: Rc<Screen>,
    requests: Receiver<Request>,
}

impl Person {
    fn at(overview: Overview) -> Self {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(Headless(window.clone()))).unwrap();
        let screen = Screen::new(HOME.into()).unwrap();
        let (sender, requests) = channel();
        screen.send_to(sender);
        window.set_size(PhysicalSize::new(1120, 780));
        screen.app.show().unwrap();
        window.dispatch_event(WindowEvent::WindowActiveChanged(true));
        let person = Self { screen, requests };
        person.hears(Event::Looked(Box::new(overview)));
        person
    }

    fn goes_to(&self, page: Page) {
        self.screen.app.invoke_go_to(page);
        self.looks();
        self.asked_for();
    }

    fn tabs(&self, times: usize) {
        for _ in 0..times {
            self.presses(Key::Tab);
        }
    }

    fn hears(&self, event: Event) {
        self.screen.hear(event);
        self.screen.draw();
        self.looks();
    }

    /// Lists fill, and small movements end, only when frames are drawn.
    fn looks(&self) {
        for _ in 0..3 {
            self.screen.app.window().take_snapshot().unwrap();
            sleep(Duration::from_millis(2));
            slint::platform::update_timers_and_animations();
        }
    }

    fn presses(&self, key: impl Into<SharedString>) {
        self.strikes(key);
        self.looks();
    }

    fn strikes(&self, key: impl Into<SharedString>) {
        let text = key.into();
        self.screen.app.window().dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        self.screen.app.window().dispatch_event(WindowEvent::KeyReleased { text });
    }

    /// Types faster than the window is drawn.
    fn types(&self, text: &str) {
        for letter in text.chars() {
            self.strikes(letter);
        }
        self.looks();
    }

    fn clicks(&self, x: f32, y: f32) {
        let position = LogicalPosition::new(x, y);
        let button = PointerEventButton::Left;
        let window = self.screen.app.window();
        window.dispatch_event(WindowEvent::PointerMoved { position });
        window.dispatch_event(WindowEvent::PointerPressed { position, button });
        window.dispatch_event(WindowEvent::PointerReleased { position, button });
        self.looks();
    }

    /// The window system hands over this key, so it can't be struck here.
    fn escapes(&self) {
        self.screen.did(State::escape);
        self.looks();
    }

    fn asked_for(&self) -> Vec<Request> {
        self.requests.try_iter().collect()
    }
}

#[test]
fn the_search_box_is_the_first_stop_and_enter_does_what_the_answer_says() {
    let person = Person::at(demo_overview());
    person.presses(Key::Tab);
    person.types("3001");
    assert_eq!(person.screen.app.get_typed(), "3001");
    person.presses(Key::Return);
    assert_eq!(person.asked_for(), [Request::Do(Task::ClosePort { port: port(3001), sure: false })]);
    assert_eq!(person.screen.app.get_typed(), "");
}

#[test]
fn the_tab_key_goes_around_without_a_stop_that_nobody_sees() {
    let person = Person::at(demo_overview());
    person.goes_to(Page::Laptop);
    person.presses(Key::Tab);
    // Backwards from the search box, and then forwards to it again.
    person.presses(Key::Backtab);
    person.presses(Key::Space);
    assert!(person.screen.app.get_about(), "the last thing on the page");
    person.escapes();
    person.presses(Key::Tab);
    person.types("3000");
    assert_eq!(person.screen.app.get_typed(), "3000");
}

#[test]
fn a_port_of_the_system_only_shows_how_to_close_it() {
    let person = Person::at(demo_overview());
    person.goes_to(Page::Ports);
    // The button of the last port.
    person.clicks(1050.0, 481.0);
    assert_eq!(person.screen.app.get_question().command, "sudo systemctl stop postgresql");
    person.escapes();
    assert_eq!(person.screen.app.get_question().title, "");
    assert_eq!(person.asked_for(), []);
}

#[test]
fn enter_on_a_dangerous_question_changes_nothing_and_the_focus_comes_back() {
    let person = Person::at(demo_overview());
    person.goes_to(Page::Apps);
    // The two ways to sort, and then the first app.
    person.tabs(TO_THE_PAGE + 3);
    person.presses(Key::Return);
    assert_eq!(person.screen.app.get_question().title, "Force Chrome to quit?");
    person.presses(Key::Return);
    assert_eq!(person.screen.app.get_question().title, "");
    assert_eq!(person.asked_for(), []);

    person.presses(Key::Return);
    assert_eq!(person.screen.app.get_question().title, "Force Chrome to quit?", "the focus came back");
    // To the other button, around to the first one, and back.
    person.tabs(3);
    person.presses(Key::Return);
    let force = Task::QuitApp { name: "Chrome".into(), how: Stop::Now };
    assert_eq!(person.asked_for(), [Request::Do(force)]);
}

#[test]
fn a_click_on_the_sidebar_opens_a_page() {
    let person = Person::at(demo_overview());
    for (y, page) in [(142.0, Page::Projects), (274.0, Page::Laptop), (98.0, Page::Overview)] {
        person.clicks(90.0, y);
        assert_eq!(person.screen.app.get_page(), page);
    }
}

#[test]
fn a_click_beside_the_answers_empties_the_search_box() {
    let person = Person::at(demo_overview());
    person.presses(Key::Tab);
    person.types("ledg");
    person.clicks(500.0, 600.0);
    assert_eq!(person.screen.app.get_typed(), "");
    person.clicks(500.0, 120.0);
    person.types("x");
    assert_eq!(person.screen.app.get_typed(), "", "the cursor is not in the box any more");
}

#[test]
fn a_typed_folder_fills_the_form_and_enter_saves_it() {
    let person = Person::at(demo_overview());
    person.goes_to(Page::Projects);
    person.tabs(TO_THE_PAGE + 1);
    person.presses(Key::Return);
    person.types("/srv/shop");
    assert_eq!(person.screen.app.get_form_folder(), "/srv/shop");
    sleep(Duration::from_millis(320));
    person.looks();
    assert_eq!(person.asked_for(), [Request::Suggest("/srv/shop".into())], "asks once the typing pauses");

    let draft = Draft {
        name: "shop".into(),
        dir: "/srv/shop".into(),
        command: "npm start".into(),
        port: Some(port(4000)),
        auto_sleep_minutes: None,
    };
    person.hears(Event::Suggested(
        "/srv/shop".into(),
        Suggestion { draft: draft.clone(), other_commands: Vec::new() },
    ));
    assert_eq!(person.screen.app.get_form_name(), "shop");
    person.presses(Key::Return);
    let task = Task::Add(draft);
    assert_eq!(person.asked_for(), [Request::Do(task.clone())]);
    person.hears(Event::Ended(task, Outcome::Done(None)));
    assert!(!person.screen.app.get_form().open);
}

#[test]
fn tab_goes_around_inside_the_form() {
    let person = Person::at(demo_overview());
    person.screen.app.invoke_add_folder();
    person.looks();
    // Choose, the name, the command, the port, the choice for sleeping, Cancel, Save, and the folder again.
    person.tabs(8);
    person.types("~");
    assert_eq!(person.screen.app.get_form_folder(), "~");
    person.presses(Key::Backtab);
    person.presses(Key::Return);
    let task = Task::Add(Draft { dir: HOME.into(), ..Draft::default() });
    assert_eq!(person.asked_for().last(), Some(&Request::Do(task)));
}

#[test]
fn a_click_on_a_row_opens_it_and_scrolls_it_into_view() {
    let person = Person::at(demo_overview());
    let portfolio = ProjectId::from_name("Portfolio");
    person.goes_to(Page::Projects);
    person.screen.app.window().set_size(PhysicalSize::new(1120, 480));
    person.looks();
    // Between the name and the buttons of the second project.
    person.clicks(600.0, 222.0);
    assert_eq!(person.asked_for(), [Request::FollowLog(Some(portfolio.clone()))]);
    person.hears(Event::Log(portfolio, vec!["ready".into()]));
    assert_eq!(person.screen.app.get_opened().output, "ready");
    // The row moved up and is still there, and a click on it closes it.
    person.clicks(600.0, 134.0);
    assert_eq!(person.asked_for(), [Request::FollowLog(None)]);
}

#[test]
fn the_focus_goes_to_the_row_when_its_button_vanishes() {
    let person = Person::at(demo_overview());
    let ledgerly = ProjectId::from_name("Ledgerly");
    person.goes_to(Page::Projects);
    // Add a folder, the row, Open, Sleep, Stop.
    person.tabs(TO_THE_PAGE + 5);
    person.presses(Key::Return);
    let stop = Task::Stop { id: ledgerly.clone(), how: Stop::Gently };
    assert_eq!(person.asked_for(), [Request::Do(stop.clone())]);
    let mut overview = demo_overview();
    overview.projects[0].state = ProjectState::Off;
    person.hears(Event::Looked(Box::new(overview)));
    person.hears(Event::Ended(stop, Outcome::Done(None)));
    person.presses(" ");
    assert_eq!(person.asked_for(), [Request::FollowLog(Some(ledgerly))]);
}

#[test]
fn the_focus_goes_back_where_it_was_when_the_form_closes() {
    let person = Person::at(demo_overview());
    person.goes_to(Page::Projects);
    person.tabs(TO_THE_PAGE + 1);
    person.presses(Key::Return);
    assert!(person.screen.app.get_form().open);
    person.escapes();
    assert!(!person.screen.app.get_form().open);
    person.presses(Key::Return);
    assert!(person.screen.app.get_form().open, "the focus is on Add a folder again");
    person.escapes();

    // From Add a folder over the nine stops of the projects and Stop both to the first dev server.
    person.tabs(11);
    person.presses(Key::Return);
    assert_eq!(person.screen.app.get_form().title, "Save as project");
    person.escapes();
    person.presses(Key::Tab);
    person.presses(Key::Return);
    assert_eq!(person.screen.app.get_form().title, "Save as project");
}
