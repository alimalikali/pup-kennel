//! Opens a window again and again and measures it from outside, as somebody in front of the screen sees it.
//!
//! `kennel-speed /usr/bin/pup-kennel` prints three numbers: the milliseconds from the start until the window is
//! drawn, which is the middle one of 11 starts, its memory after 10 seconds in MB, and how much of a core it
//! needs while it is open, in percent. It needs an X11 screen.

use std::{
    env,
    error::Error,
    ffi::OsString,
    fs,
    io::Read as _,
    process::{Child, Command, ExitCode, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};

use rustix::param::clock_ticks_per_second;
use x11rb::{
    CURRENT_TIME,
    connection::Connection as _,
    protocol::xproto::{Atom, AtomEnum, ConnectionExt as _, ImageFormat, InputFocus, Window},
    rust_connection::RustConnection,
};

/// The colour of the window where nothing lies on it: `field` in `crates/app/ui/theme.slint`.
const FIELD: u32 = 0x0017_232e;

/// The colour of its sidebar: `well` in the same file.
const SIDEBAR: u32 = 0x0012_1c25;

/// An odd number, so that one is in the middle.
const STARTS: usize = 11;

/// A window that is not drawn by then never will be.
const PATIENCE: Duration = Duration::from_secs(20);

/// When its memory is read, and for how long its processor time is counted after that.
const SETTLED: Duration = Duration::from_secs(10);
const WATCHED: Duration = Duration::from_secs(15);

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn main() -> ExitCode {
    match measure() {
        Ok(numbers) => {
            println!("{numbers}");
            ExitCode::SUCCESS
        }
        Err(problem) => {
            eprintln!("{problem}");
            ExitCode::FAILURE
        }
    }
}

fn measure() -> Result<String> {
    let mut words = env::args_os().skip(1);
    let program = words.next().ok_or("Which program? For example `kennel-speed /usr/bin/pup-kennel`")?;
    let arguments: Vec<OsString> = words.collect();
    let screen = Screen::new()?;
    let mut times = Vec::with_capacity(STARTS);
    for _ in 1..STARTS {
        times.push(Opened::new(&screen, &program, &arguments)?.after);
        // The end of one keeps the laptop busy for a moment, and that is not the next one's fault.
        sleep(Duration::from_millis(100));
    }
    let opened = Opened::new(&screen, &program, &arguments)?;
    times.push(opened.after);
    times.sort_unstable();
    let drawn = times[STARTS / 2].as_secs_f64() * 1000.0;

    // It looks at the laptop more often while somebody works in it.
    screen.connection.set_input_focus(InputFocus::PARENT, opened.window, CURRENT_TIME)?.check()?;
    sleep(SETTLED);
    let memory = opened.memory()?;
    let before = opened.busy()?;
    sleep(WATCHED);
    let processor = (opened.busy()? - before) / WATCHED.as_secs_f64() * 100.0;
    Ok(format!("{drawn:.0} {memory:.1} {processor:.2}"))
}

/// A program whose window is drawn. It ends together with this value.
struct Opened {
    program: Child,
    window: Window,
    /// How long after the start the window was drawn.
    after: Duration,
}

impl Opened {
    fn new(screen: &Screen, program: &OsString, arguments: &[OsString]) -> Result<Self> {
        let start = Instant::now();
        let program = Command::new(program).args(arguments).stderr(Stdio::piped()).spawn()?;
        let mut opened = Self { program, window: 0, after: Duration::ZERO };
        loop {
            if let Some(window) = screen.window_drawn_by(opened.program.id()) {
                (opened.window, opened.after) = (window, start.elapsed());
                return Ok(opened);
            }
            if opened.program.try_wait()?.is_some() || start.elapsed() > PATIENCE {
                opened.program.kill()?;
                let mut said = String::new();
                if let Some(errors) = &mut opened.program.stderr {
                    errors.read_to_string(&mut said)?;
                }
                return Err(format!("The window was not drawn. {}", said.trim_end()).into());
            }
            sleep(Duration::from_micros(300));
        }
    }

    /// Its memory in MB, with everything that it shares with others.
    fn memory(&self) -> Result<f64> {
        let status = fs::read_to_string(format!("/proc/{}/status", self.program.id()))?;
        let resident = status.lines().find_map(|line| line.strip_prefix("VmRSS:"));
        let kilobytes: f64 =
            resident.ok_or("The program has ended")?.trim_matches(['\t', ' ', 'k', 'B']).parse()?;
        Ok(kilobytes * 1024.0 / 1e6)
    }

    /// For how many seconds it has kept a core busy.
    fn busy(&self) -> Result<f64> {
        let stat = fs::read_to_string(format!("/proc/{}/stat", self.program.id()))?;
        // The name of the program is in brackets, and there may be anything in it.
        let numbers = stat.rsplit_once(") ").ok_or("The program has ended")?.1.split(' ');
        let ticks: u64 =
            numbers.skip(11).take(2).map(str::parse::<u64>).sum::<std::result::Result<_, _>>()?;
        Ok(ticks as f64 / clock_ticks_per_second() as f64)
    }
}

impl Drop for Opened {
    fn drop(&mut self) {
        let _ = self.program.kill();
        let _ = self.program.wait();
    }
}

/// The screen with everything that is on it.
struct Screen {
    connection: RustConnection,
    root: Window,
    /// Where window managers list all windows.
    list: Atom,
    /// Where a window says which process it belongs to.
    process: Atom,
}

impl Screen {
    fn new() -> Result<Self> {
        let (connection, number) = x11rb::connect(None)?;
        let root = connection.setup().roots.get(number).ok_or("There is no screen")?.root;
        let list = connection.intern_atom(false, b"_NET_CLIENT_LIST")?.reply()?.atom;
        let process = connection.intern_atom(false, b"_NET_WM_PID")?.reply()?.atom;
        Ok(Self { connection, root, list, process })
    }

    fn window_drawn_by(&self, process: u32) -> Option<Window> {
        let mut windows = self.numbers(self.root, self.list, AtomEnum::WINDOW).unwrap_or_default();
        // Without a window manager they lie directly on the screen.
        if windows.is_empty() {
            windows = self.connection.query_tree(self.root).ok()?.reply().ok()?.children;
        }
        windows.into_iter().find(|window| {
            self.numbers(*window, self.process, AtomEnum::CARDINAL).is_some_and(|owner| owner == [process])
                && self.is_drawn(*window) == Some(true)
        })
    }

    /// Whether two opposite corners have their colours, the sidebar and the page. Nothing while it is not on the screen.
    fn is_drawn(&self, window: Window) -> Option<bool> {
        let size = self.connection.get_geometry(window).ok()?.reply().ok()?;
        let has_colour = |colour: u32, x: u16, y: u16| {
            let (x, y) = (i16::try_from(x).ok()?, i16::try_from(y).ok()?);
            let image = self.connection.get_image(ImageFormat::Z_PIXMAP, window, x, y, 1, 1, !0).ok()?;
            let pixel = u32::from_le_bytes(*image.reply().ok()?.data.first_chunk()?);
            Some(pixel & 0x00ff_ffff == colour)
        };
        Some(
            has_colour(SIDEBAR, 2, 2)?
                && has_colour(FIELD, size.width.checked_sub(3)?, size.height.checked_sub(3)?)?,
        )
    }

    fn numbers(&self, window: Window, name: Atom, kind: AtomEnum) -> Option<Vec<u32>> {
        let answer = self.connection.get_property(false, window, name, kind, 0, 4096).ok()?.reply().ok()?;
        Some(answer.value32()?.collect())
    }
}
