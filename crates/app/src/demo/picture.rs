//! Draws the window into a file, without a screen.

use std::{
    fs::File,
    io::BufWriter,
    path::{Path, PathBuf},
    rc::Rc,
    thread::sleep,
    time::Duration,
};

use kennel_core::{
    ProjectId,
    testing::{HOME, port},
};
use slint::{
    ComponentHandle as _, PhysicalSize, PlatformError,
    platform::{
        Platform, WindowAdapter, WindowEvent,
        software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
    },
};

use super::{
    laptop::{Data, Laptop},
    worker::{failure, log, startup, suggestion},
};
use crate::{
    messages::{Event, Outcome, Task},
    ui::{Action, Page},
    window::Screen,
};

/// What to draw, from the arguments.
#[derive(Debug, Default)]
pub struct Wanted {
    /// The file to write. Without one, the window opens.
    pub file: Option<PathBuf>,
    /// The pretend laptop.
    pub data: Data,
    size: (u32, u32),
    scale: f32,
    show: Vec<String>,
}

impl Wanted {
    /// Read `[--data NAME] [--screenshot FILE] [--size WxH] [--scale N] [--show THING,THING]`.
    pub fn read(mut arguments: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut wanted = Self { size: (1120, 780), scale: 1.0, ..Self::default() };
        while let Some(name) = arguments.next() {
            let value = arguments.next().ok_or_else(|| format!("{name} needs a value"))?;
            let wrong = || format!("{name} can't be {value}");
            match name.as_str() {
                "--screenshot" => wanted.file = Some(value.into()),
                "--data" => wanted.data = Data::from_name(&value).ok_or_else(wrong)?,
                "--scale" => wanted.scale = value.parse().map_err(|_| wrong())?,
                "--show" => wanted.show = value.split(',').map(str::to_owned).collect(),
                "--size" => {
                    let (width, height) = value.split_once('x').ok_or_else(wrong)?;
                    let number = |text: &str| text.parse().map_err(|_| wrong());
                    wanted.size = (number(width)?, number(height)?);
                }
                _ => return Err(format!("There is no option {name}")),
            }
        }
        Ok(wanted)
    }
}

/// A platform with one window that lives only in memory.
struct Headless(Rc<MinimalSoftwareWindow>);

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.0.clone())
    }
}

/// Draw the window and write it to `file`.
pub fn take(wanted: &Wanted, file: &Path) -> Result<(), String> {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(window.clone()))).map_err(|error| error.to_string())?;
    let screen = Screen::new(HOME.into()).map_err(|error| error.to_string())?;
    window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: wanted.scale });
    let pixels = |length: u32| (f64::from(length) * f64::from(wanted.scale)).round() as u32;
    window.set_size(PhysicalSize::new(pixels(wanted.size.0), pixels(wanted.size.1)));
    screen.app.show().map_err(|error| error.to_string())?;
    window.dispatch_event(WindowEvent::WindowActiveChanged(true));

    let mut laptop = Laptop::new(wanted.data);
    for second in 0..60 {
        laptop.second = second;
        screen.hear(Event::Looked(Box::new(laptop.look())));
    }
    screen.draw();
    settle(&screen)?;
    for thing in &wanted.show {
        show(&screen, thing)?;
        settle(&screen)?;
    }
    let picture = screen.app.window().take_snapshot().map_err(|error| error.to_string())?;
    let file = File::create(file).map_err(|error| error.to_string())?;
    let mut encoder = png::Encoder::new(BufWriter::new(file), picture.width(), picture.height());
    encoder.set_color(png::ColorType::Rgba);
    encoder
        .write_header()
        .and_then(|mut writer| writer.write_image_data(picture.as_bytes()))
        .map_err(|error| error.to_string())
}

/// Draw a frame, because lists fill only when they are drawn, and let small movements end.
fn settle(screen: &Screen) -> Result<(), String> {
    for _ in 0..4 {
        screen.app.window().take_snapshot().map_err(|error| error.to_string())?;
        sleep(Duration::from_millis(60));
        slint::platform::update_timers_and_animations();
    }
    Ok(())
}

fn show(screen: &Screen, thing: &str) -> Result<(), String> {
    let (name, value) = thing.split_once(':').unwrap_or((thing, ""));
    match name {
        "empty" => {
            screen.hear(Event::Looked(Box::new(Laptop::new(Data::Empty).look())));
            screen.draw();
        }
        "projects" => screen.app.invoke_go_to(Page::Projects),
        "ports" => screen.app.invoke_go_to(Page::Ports),
        "apps" => screen.app.invoke_go_to(Page::Apps),
        "laptop" => {
            screen.app.invoke_go_to(Page::Laptop);
            screen.hear(Event::Startup(startup()));
            screen.draw();
        }
        "quit" => screen.app.invoke_quit_app("Chrome".into(), false),
        "force" => screen.app.invoke_quit_app("Chrome".into(), true),
        "system" => screen.app.invoke_act_on_port("5432".into(), Action::Stop),
        "bottom" => screen.app.invoke_scroll_to_end(),
        "about" => screen.app.invoke_show_about(),
        "form" => {
            screen.app.invoke_add_folder();
            let dir = Path::new(HOME).join("Dev/recipe-box");
            screen.hear(Event::Picked(Some(dir.clone())));
            screen.hear(Event::Suggested(dir.clone(), suggestion(&dir)));
            screen.draw();
        }
        "edit" => screen.app.invoke_act_on_project("ledgerly".into(), Action::Edit),
        "remove" => {
            screen.app.invoke_act_on_project("ledgerly".into(), Action::Edit);
            screen.app.invoke_remove_project();
        }
        "failed" => {
            let id = ProjectId::from_name("PayrollX server");
            screen.hear(Event::Ended(Task::Start { id: id.clone(), take_port: false }, failure(&id)));
            screen.draw();
        }
        "done" => {
            let task = Task::ClosePort { port: port(3000), sure: false };
            screen.hear(Event::Ended(task, Outcome::Done(Some("Port 3000 is free".into()))));
            screen.draw();
        }
        "log" => {
            let id = ProjectId::from_name("Ledgerly");
            screen.app.invoke_toggle_project(id.as_str().into());
            screen.hear(Event::Log(id.clone(), log(&id, 70)));
            screen.draw();
        }
        "search" => {
            screen.app.invoke_focus_search();
            screen.app.invoke_look_for(value.into());
        }
        _ => return Err(format!("There is no {thing} to show")),
    }
    Ok(())
}
