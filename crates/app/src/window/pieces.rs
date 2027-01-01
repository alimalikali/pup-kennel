//! After a change only a piece of the window is drawn again. It has to look as if everything was.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

use kennel_core::{
    ProjectId,
    testing::{HOME, demo_overview},
};
use slint::{
    ComponentHandle as _, LogicalPosition, PhysicalSize, PlatformError, Rgb8Pixel,
    platform::{
        Key, Platform, PointerEventButton, WindowAdapter, WindowEvent,
        software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
    },
};

use super::{screen::Screen, state::State};
use crate::{
    messages::{Event, Outcome, Task},
    ui::Page,
};

/// A platform with windows that live only in memory, and with a clock that a test moves on.
struct Headless {
    /// The windows that are still to be given out.
    windows: RefCell<Vec<Rc<MinimalSoftwareWindow>>>,
    clock: Rc<Cell<Duration>>,
}

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.windows.borrow_mut().pop().unwrap())
    }

    fn duration_since_start(&self) -> Duration {
        self.clock.get()
    }
}

/// A window and what is on its screen.
struct Drawn {
    window: Rc<MinimalSoftwareWindow>,
    screen: Rc<Screen>,
    picture: Vec<Rgb8Pixel>,
    width: usize,
}

impl Drawn {
    fn new(window: Rc<MinimalSoftwareWindow>, size: PhysicalSize, scale_factor: f32) -> Self {
        let screen = Screen::new(HOME.into()).unwrap();
        window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor });
        window.set_size(size);
        screen.app.show().unwrap();
        window.dispatch_event(WindowEvent::WindowActiveChanged(true));
        let width = size.width as usize;
        let picture = vec![Rgb8Pixel::default(); width * size.height as usize];
        Self { window, screen, picture, width }
    }

    fn draw(&mut self) {
        self.window.draw_if_needed(|renderer| {
            renderer.render(&mut self.picture, self.width);
        });
    }
}

/// Does the same in two windows. One draws only what has changed, the other always everything.
struct Twins {
    pieces: Drawn,
    whole: Drawn,
    clock: Rc<Cell<Duration>>,
    seconds: u16,
    wrong: Vec<String>,
}

impl Twins {
    fn at(width: f32, height: f32, scale: f32) -> Self {
        let pieces = MinimalSoftwareWindow::new(RepaintBufferType::ReusedBuffer);
        let whole = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        let clock = Rc::new(Cell::new(Duration::ZERO));
        let windows = RefCell::new(vec![whole.clone(), pieces.clone()]);
        slint::platform::set_platform(Box::new(Headless { windows, clock: Rc::clone(&clock) })).unwrap();
        let size = PhysicalSize::new((width * scale).round() as u32, (height * scale).round() as u32);
        let (pieces, whole) = (Drawn::new(pieces, size, scale), Drawn::new(whole, size, scale));
        let mut twins = Self { pieces, whole, clock, seconds: 0, wrong: Vec::new() };
        twins.gets_other_numbers();
        twins
    }

    /// Do something in both windows, and compare them once every movement has ended.
    fn both(&mut self, what: &str, act: impl Fn(&Drawn)) {
        act(&self.pieces);
        act(&self.whole);
        for _ in 0..2 {
            self.clock.set(self.clock.get() + Duration::from_millis(100));
            slint::platform::update_timers_and_animations();
            self.pieces.draw();
        }
        self.whole.draw();
        if let Some(difference) = self.difference() {
            self.wrong.push(format!("{what}: {difference}"));
            self.pieces.picture.clone_from(&self.whole.picture);
        }
    }

    fn difference(&self) -> Option<String> {
        if self.pieces.picture == self.whole.picture {
            return None;
        }
        let width = self.whole.width;
        let scale = self.whole.window.scale_factor();
        let apart = |piece: &Rgb8Pixel, whole: &Rgb8Pixel| {
            piece.r.abs_diff(whole.r).max(piece.g.abs_diff(whole.g)).max(piece.b.abs_diff(whole.b))
        };
        // The icons of the sidebar are lines like those of the charts, so their edges can be blended twice, too.
        let is_icon = |index: usize| (24.0..=44.0).contains(&((index % width) as f32 / scale));
        let pixels = self.pieces.picture.iter().zip(&self.whole.picture).enumerate();
        let wrong: Vec<_> = pixels
            .map(|(index, (piece, whole))| (index, apart(piece, whole)))
            .filter(|(index, apart)| *apart > if is_icon(*index) { 48 } else { 0 })
            .map(|(index, _)| (index % width, index / width))
            .collect();
        let (left, right) = (wrong.iter().map(|at| at.0).min()?, wrong.iter().map(|at| at.0).max()?);
        let (top, bottom) = (wrong.first()?.1, wrong.last()?.1);
        // The tip of a letter may stick out of its text, and then it has the shade that was there before.
        (wrong.len() > 8).then(|| format!("{} pixels in {left}..={right}, {top}..={bottom}", wrong.len()))
    }

    fn hears(&mut self, what: &str, event: &Event) {
        self.both(what, |one| {
            one.screen.hear(event.clone());
            one.screen.draw();
        });
    }

    /// Not more than four times, because then the small lines begin. Slint blends their edges twice where two
    /// pieces overlap, which nobody can see.
    fn gets_other_numbers(&mut self) {
        self.seconds += 1;
        assert!(self.seconds < 5);
        let mut overview = demo_overview();
        overview.machine.cpu = 9.0 + 27.0 * f32::from(self.seconds);
        overview.machine.memory.used += 1_300_000_000 * u64::from(self.seconds);
        overview.machine.network.incoming = 770_000 * u64::from(self.seconds);
        for project in &mut overview.projects {
            project.memory += 93_000_000 * u64::from(self.seconds);
            project.cpu = 17.0 * f32::from(self.seconds);
        }
        self.hears("other numbers", &Event::Looked(Box::new(overview)));
    }

    fn does(&mut self, what: &str, event: &WindowEvent) {
        self.both(what, |one| one.window.dispatch_event(event.clone()));
    }

    fn presses(&mut self, key: Key) {
        self.both(&format!("pressing {key:?}"), |one| {
            one.window.dispatch_event(WindowEvent::KeyPressed { text: key.into() });
            one.window.dispatch_event(WindowEvent::KeyReleased { text: key.into() });
        });
    }

    fn points_at(&mut self, x: f32, y: f32) {
        let position = LogicalPosition::new(x, y);
        self.does(&format!("pointing at {x}, {y}"), &WindowEvent::PointerMoved { position });
    }

    /// Over everything from the top to the bottom, on the left and over the buttons.
    fn wanders(&mut self) {
        let window = self.whole.screen.app.window();
        let size = window.size().to_logical(window.scale_factor());
        for y in (90..size.height as u16).step_by(26) {
            self.points_at(400.0, f32::from(y));
            self.points_at(size.width - 60.0, f32::from(y));
        }
    }

    fn scrolls(&mut self, by: f32) {
        let position = LogicalPosition::new(300.0, 240.0);
        self.does("scrolling", &WindowEvent::PointerScrolled { position, delta_x: 0.0, delta_y: by });
    }

    fn clicks(&mut self, x: f32, y: f32) {
        let position = LogicalPosition::new(x, y);
        let button = PointerEventButton::Left;
        self.points_at(x, y);
        self.both(&format!("a click at {x}, {y}"), |one| {
            one.window.dispatch_event(WindowEvent::PointerPressed { position, button });
            one.window.dispatch_event(WindowEvent::PointerReleased { position, button });
        });
    }

    fn goes_to(&mut self, page: Page) {
        self.both(&format!("going to {page:?}"), |one| one.screen.app.invoke_go_to(page));
    }

    fn escapes(&mut self) {
        self.both("closing it", |one| one.screen.did(State::escape));
    }

    fn look_the_same(&self) {
        assert!(self.wrong.is_empty(), "{}", self.wrong.join("\n"));
    }
}

fn the_page(scale: f32) {
    let mut twins = Twins::at(1120.0, 780.0, scale);
    twins.gets_other_numbers();
    twins.wanders();
    for _ in 0..7 {
        twins.presses(Key::Tab);
    }
    twins.gets_other_numbers();
    twins.scrolls(-90.0);
    twins.wanders();
    twins.gets_other_numbers();
    twins.look_the_same();
}

fn the_other_pages(scale: f32) {
    let mut twins = Twins::at(1120.0, 780.0, scale);
    for page in [Page::Ports, Page::Apps, Page::Laptop] {
        twins.goes_to(page);
        twins.gets_other_numbers();
        twins.wanders();
    }
    twins.goes_to(Page::Apps);
    twins.both("a question", |one| one.screen.app.invoke_quit_app("Chrome".into(), true));
    twins.presses(Key::Tab);
    twins.escapes();
    twins.look_the_same();
}

fn an_open_row(scale: f32) {
    let mut twins = Twins::at(1120.0, 780.0, scale);
    let ledgerly = ProjectId::from_name("Ledgerly");
    twins.goes_to(Page::Projects);
    twins.clicks(600.0, 166.0);
    let log = |count: usize| Event::Log(ledgerly.clone(), vec!["ready".into(); count]);
    twins.hears("a log", &log(3));
    twins.hears("more of it", &log(12));
    twins.gets_other_numbers();
    twins.scrolls(-33.0);
    twins.wanders();
    twins.hears("a task", &Event::Began(Task::Restart(ledgerly)));
    twins.gets_other_numbers();
    twins.clicks(600.0, 133.0);
    twins.look_the_same();
}

fn answers_and_messages(scale: f32) {
    let mut twins = Twins::at(1120.0, 780.0, scale);
    twins.presses(Key::Tab);
    twins.does("typing", &WindowEvent::KeyPressed { text: "e".into() });
    twins.presses(Key::DownArrow);
    twins.presses(Key::DownArrow);
    twins.gets_other_numbers();
    twins.wanders();
    twins.escapes();

    let task = Task::Restart(ProjectId::from_name("Ledgerly"));
    let failed =
        Outcome::Failed { message: "It ended".into(), last_lines: vec!["why".into(); 4], offer: None };
    twins.hears("a message that stays", &Event::Ended(task.clone(), failed));
    twins.scrolls(-41.0);
    twins.gets_other_numbers();
    twins.escapes();
    let done = Outcome::Done(Some("Port 3000 is free".into()));
    twins.hears("a message that goes", &Event::Ended(task, done));
    twins.gets_other_numbers();
    twins.look_the_same();
}

fn the_form_and_about(scale: f32) {
    let mut twins = Twins::at(720.0, 480.0, scale);
    twins.gets_other_numbers();
    twins.both("the form", |one| one.screen.app.invoke_add_folder());
    for _ in 0..8 {
        twins.presses(Key::Tab);
    }
    for by in [-29.0, -29.0, 23.0, 23.0] {
        twins.scrolls(by);
    }
    twins.wanders();
    twins.gets_other_numbers();
    twins.escapes();
    twins.both("about", |one| one.screen.app.invoke_show_about());
    twins.gets_other_numbers();
    twins.escapes();
    twins.look_the_same();
}

// At these scales a pixel of the drawing is not a whole number of pixels on the screen.

#[test]
fn draws_pieces_of_the_page_at_scale_1_25() {
    the_page(1.25);
}

#[test]
fn draws_pieces_of_the_page_at_scale_1_5() {
    the_page(1.5);
}

#[test]
fn draws_pieces_of_the_other_pages() {
    the_other_pages(1.25);
}

#[test]
fn draws_pieces_of_an_open_row() {
    an_open_row(1.25);
}

#[test]
fn draws_pieces_of_answers_and_messages() {
    answers_and_messages(1.25);
}

#[test]
fn draws_pieces_of_the_form_and_about() {
    the_form_and_about(1.25);
}
