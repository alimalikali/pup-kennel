//! The whole window without a screen: keys and clicks go in, requests come out.

use std::{
    rc::Rc,
    sync::mpsc::{Receiver, channel},
    thread::sleep,
    time::Duration,
};

use kennel_core::{
    Overview,
    testing::{HOME, demo_overview, port},
};
use slint::{
    ComponentHandle as _, LogicalPosition, PhysicalSize, PlatformError, SharedString,
    platform::{
        Key, Platform, PointerEventButton, WindowAdapter, WindowEvent,
        software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
    },
};

use super::screen::Screen;
use crate::messages::{Event, Request, Task};

/// A platform with one window that lives only in memory. Every test has its own thread and so its own.
struct Headless(Rc<MinimalSoftwareWindow>);

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.0.clone())
    }
}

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
        window.set_size(PhysicalSize::new(1000, 780));
        screen.app.show().unwrap();
        window.dispatch_event(WindowEvent::WindowActiveChanged(true));
        let person = Self { screen, requests };
        person.hears(Event::Looked(Box::new(overview)));
        person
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
        let text = key.into();
        self.screen.app.window().dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        self.screen.app.window().dispatch_event(WindowEvent::KeyReleased { text });
        self.looks();
    }

    fn types(&self, text: &str) {
        for letter in text.chars() {
            self.presses(letter);
        }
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
fn a_click_on_a_port_puts_it_into_the_search_box() {
    let person = Person::at(demo_overview());
    person.screen.app.invoke_pick_port("5432".into());
    person.looks();
    assert_eq!(person.screen.app.get_typed(), "5432");
    // The first answer lies right below the box.
    person.clicks(300.0, 105.0);
    assert_eq!(person.screen.app.get_typed(), "");
    assert_eq!(person.asked_for(), []);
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
