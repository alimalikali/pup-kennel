//! What somebody can type.

use std::{num::NonZeroU16, path::PathBuf, str::FromStr};

use clap::{Args as Options, Parser, Subcommand, ValueEnum};
use kennel_core::{Draft, Port};

/// See what your laptop runs, and start, sleep and stop your projects.
///
/// Without a command it shows the sentence of the moment, your projects, and dev servers that run outside
/// Kennel.
#[derive(Debug, Parser)]
#[command(name = "kennel", version, disable_help_subcommand = true)]
pub struct Args {
    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Show saved projects and what they are doing
    List(Format),
    /// Show every port in use and who holds it
    Ports(Format),
    /// Show the laptop: processor, memory, disk, network, temperature, battery, and who uses the memory
    Status(Format),
    /// Show dev servers that were left running
    Leftovers {
        /// Stop them all
        #[arg(long, conflicts_with = "json")]
        stop: bool,
        #[command(flatten)]
        format: Format,
    },
    /// Start a project and wait until it listens
    Start {
        /// Its name, its id, or the beginning of either
        project: String,
        /// Don't wait until it listens
        #[arg(long)]
        no_wait: bool,
        /// Stop whoever holds its port first
        #[arg(long)]
        take_port: bool,
    },
    /// Stop projects, or close ports: kennel stop 3000
    Stop {
        /// Projects or ports. A number is always a port
        #[arg(required = true, value_name = "PROJECT OR PORT")]
        targets: Vec<String>,
        /// Force it at once
        #[arg(long)]
        now: bool,
        /// Also stop a program that is not a dev server
        #[arg(long)]
        yes: bool,
    },
    /// Stop a project if it runs, and start it again
    Restart {
        /// Its name, its id, or the beginning of either
        project: String,
    },
    /// Put a project to sleep. It wakes when somebody opens its page
    Sleep {
        /// Its name, its id, or the beginning of either
        project: String,
    },
    /// Wake a project
    Wake {
        /// Its name, its id, or the beginning of either
        #[arg(required_unless_present = "all")]
        project: Option<String>,
        /// Wake every project
        #[arg(long, conflicts_with = "project")]
        all: bool,
    },
    /// Open a project in the browser. Starts or wakes it first if needed
    Open {
        /// Its name, its id, or the beginning of either
        project: String,
    },
    /// Show the last lines that a project printed
    Logs {
        /// Its name, its id, or the beginning of either
        project: String,
        /// How many lines to show
        #[arg(short = 'n', long, default_value_t = 50)]
        lines: usize,
        /// Keep following until Ctrl+C
        #[arg(short, long)]
        follow: bool,
    },
    /// Save a project. Fills in the name, command and port from the folder's files
    Add {
        /// Its folder. Without one, the folder you are in
        folder: Option<PathBuf>,
        #[command(flatten)]
        changes: Changes,
    },
    /// Change a saved project
    Edit {
        /// Its name, its id, or the beginning of either
        project: String,
        /// The folder its command runs in
        #[arg(long)]
        folder: Option<PathBuf>,
        #[command(flatten)]
        changes: Changes,
    },
    /// Remove a project from Kennel. Its folder is not touched
    Remove {
        /// Its name, its id, or the beginning of either
        project: String,
    },
    /// Take over the port names saved in pup-portman
    Import,
    /// Open the window
    Window,
    /// Check what Kennel needs from this laptop
    Doctor,
    /// Print tab completions for a shell
    Completions {
        /// The shell
        shell: Shell,
    },
    /// Look after sleeping projects. systemd starts this when a project sleeps
    #[command(hide = true)]
    Watch,
}

#[derive(Clone, Copy, Debug, Options)]
pub struct Format {
    /// Print JSON for other programs
    #[arg(long)]
    pub json: bool,
}

/// What somebody wants to be different from what is saved or suggested.
#[derive(Clone, Debug, Default, PartialEq, Eq, Options)]
pub struct Changes {
    /// The name that lists show
    #[arg(long)]
    pub name: Option<String>,
    /// The command that starts it, as you type it in a terminal
    #[arg(long)]
    pub command: Option<String>,
    /// The port it normally listens on, or none
    #[arg(long, value_name = "PORT OR NONE")]
    pub port: Option<Choice<Port>>,
    /// Put it to sleep after this many minutes without visitors, or off
    #[arg(long, value_name = "MINUTES OR OFF")]
    pub auto_sleep: Option<Choice<NonZeroU16>>,
}

impl Changes {
    pub fn apply_to(self, draft: Draft) -> Draft {
        Draft {
            name: self.name.unwrap_or(draft.name),
            dir: draft.dir,
            command: self.command.unwrap_or(draft.command),
            port: self.port.map_or(draft.port, |choice| choice.0),
            auto_sleep_minutes: self.auto_sleep.map_or(draft.auto_sleep_minutes, |choice| choice.0),
        }
    }
}

/// A value, or the word that stands for none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choice<T>(pub Option<T>);

impl FromStr for Choice<Port> {
    type Err = &'static str;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        match text {
            "none" => Ok(Self(None)),
            _ => {
                text.parse().map(|port| Self(Some(port))).map_err(|_| "use a number from 1 to 65535, or none")
            }
        }
    }
}

impl FromStr for Choice<NonZeroU16> {
    type Err = &'static str;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        match text {
            "off" => Ok(Self(None)),
            _ => {
                text.parse().map(|minutes| Self(Some(minutes))).map_err(|_| "use a number of minutes, or off")
            }
        }
    }
}

/// The shells that `kennel completions` knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Shell {
    Bash,
    Zsh,
    Fish,
}
