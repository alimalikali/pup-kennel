//! The text that a command prints, and what the place where it goes can show.

use std::{
    env,
    io::{self, ErrorKind, IsTerminal, Write},
    os::fd::AsFd,
    time::Duration,
};

use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    termios::tcgetwinsize,
};

use crate::exit::{Exit, Failure};

/// Write text in one go. `false` when nobody reads any more, as after `kennel ports | head -1`.
pub fn write(text: &str) -> Result<bool, Failure> {
    let mut stdout = io::stdout().lock();
    match stdout.write_all(text.as_bytes()).and_then(|()| stdout.flush()) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == ErrorKind::BrokenPipe => Ok(false),
        Err(error) => Err(Failure::new(Exit::Failed, format!("Could not write the answer: {error}"))),
    }
}

/// Wait before writing again. `false` as soon as nobody reads any more.
pub fn wait(time: Duration) -> bool {
    let (stdout, time) = (io::stdout(), Timespec::try_from(time).ok());
    // Linux says without being asked that the reader left.
    !matches!(poll(&mut [PollFd::new(&stdout, PollFlags::empty())], time.as_ref()), Ok(1..))
}

/// What the place that shows the text can do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Look {
    /// Whether it shows colours.
    pub colours: bool,
    /// How many columns a line has. `None` when nobody cuts lines, as in a file.
    pub width: Option<usize>,
}

impl Look {
    /// What standard output can do now.
    pub fn of_stdout() -> Self {
        let stdout = io::stdout();
        if !stdout.is_terminal() {
            return Self::default();
        }
        let is_plain = env::var_os("NO_COLOR").is_some_and(|value| !value.is_empty())
            || env::var_os("TERM").is_some_and(|name| name == "dumb");
        Self { colours: !is_plain, width: Some(columns(&stdout)) }
    }
}

/// How many columns a terminal has.
pub fn columns(terminal: impl AsFd) -> usize {
    match tcgetwinsize(terminal).map_or(0, |size| size.ws_col) {
        0 => 80,
        columns => columns.into(),
    }
}

/// What a piece of text means. The colours are those of the window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tone {
    #[default]
    Plain,
    Strong,
    Quiet,
    Awake,
    Asleep,
    /// Something to look at, such as a dev server that was left running.
    Warning,
}

impl Tone {
    const fn code(self) -> &'static str {
        match self {
            Self::Plain => "",
            Self::Strong => "1",
            Self::Quiet => "2",
            Self::Awake => "32",
            Self::Asleep => "38;5;105",
            Self::Warning => "38;5;209",
        }
    }
}

/// Collects the text of a command, so that it can be written in one go.
#[derive(Debug, Default)]
pub struct Page {
    pub look: Look,
    text: String,
}

impl Page {
    pub fn new(look: Look) -> Self {
        Self { look, text: String::new() }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Add text as it is.
    pub fn add(&mut self, text: &str, tone: Tone) {
        if self.look.colours && tone != Tone::Plain && !text.is_empty() {
            for part in ["\x1b[", tone.code(), "m", text, "\x1b[0m"] {
                self.text.push_str(part);
            }
        } else {
            self.text.push_str(text);
        }
    }

    /// Add a line.
    pub fn line(&mut self, text: impl AsRef<str>) {
        self.line_in(text, Tone::Plain);
    }

    /// Add a line in a tone.
    pub fn line_in(&mut self, text: impl AsRef<str>, tone: Tone) {
        self.add(text.as_ref(), tone);
        self.text.push('\n');
    }

    /// Add an empty line between two parts.
    pub fn gap(&mut self) {
        if !self.text.is_empty() {
            self.text.push('\n');
        }
    }
}
