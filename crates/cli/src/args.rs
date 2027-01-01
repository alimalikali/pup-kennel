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
    /// Quit an app, such as a browser. It can still ask about unsaved work
    Quit {
        /// Its name, as in `kennel status`
        app: String,
        /// End it at once. Unsaved work is lost
        #[arg(long)]
        now: bool,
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

#[cfg(test)]
mod tests {
    use clap::CommandFactory;
    use kennel_core::testing::{port, project};

    use super::*;

    #[test]
    fn has_every_command_and_option_of_the_manual() {
        let manual = include_str!("../../../docs/CLI.md");
        let kennel = Args::command();
        let mut in_manual = Vec::new();
        for line in manual.lines().filter_map(|line| line.strip_prefix("| `kennel ")) {
            let (usage, text) = line.split_once("` | ").unwrap();
            let name = usage.split(' ').next().unwrap();
            let command = kennel.find_subcommand(name).unwrap_or_else(|| panic!("there is no kennel {name}"));
            for option in text.split('`').skip(1).step_by(2).filter_map(|code| code.strip_prefix("--")) {
                let option = option.split(' ').next().unwrap();
                let is_there = command.get_arguments().any(|argument| argument.get_long() == Some(option));
                assert!(is_there, "kennel {name} has no --{option}");
            }
            in_manual.push(name);
        }
        let shown = kennel.get_subcommands().filter(|command| !command.is_hide_set());
        assert_eq!(shown.map(clap::Command::get_name).collect::<Vec<_>>(), in_manual);
        for name in ["list", "ports", "status", "leftovers"] {
            assert!(Args::try_parse_from(["kennel", name, "--json"]).is_ok(), "{name}");
        }
    }

    #[test]
    fn is_sound() {
        Args::command().debug_assert();
    }

    fn changes(options: &[&str]) -> Result<Changes, String> {
        let typed = ["kennel", "edit", "shop"].iter().chain(options);
        match Args::try_parse_from(typed).map_err(|error| error.to_string())?.command {
            Some(Command::Edit { changes, .. }) => Ok(changes),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn changes_only_what_was_typed() {
        let mut saved = Draft::from(project("Shop", "npm run dev", 3000));
        saved.auto_sleep_minutes = NonZeroU16::new(30);
        let change = |options| changes(options).unwrap().apply_to(saved.clone());
        assert_eq!(change(&["--name", "Store"]), Draft { name: "Store".into(), ..saved.clone() });
        assert_eq!(change(&["--port", ":5173"]), Draft { port: Some(port(5173)), ..saved.clone() });
        let nothing = Draft { port: None, auto_sleep_minutes: None, ..saved.clone() };
        assert_eq!(change(&["--port", "none", "--auto-sleep", "off"]), nothing);
        for wrong in [["--port", "0"], ["--port", "x"], ["--auto-sleep", "0"], ["--auto-sleep", "5m"]] {
            assert!(changes(&wrong).unwrap_err().contains("use a number"), "{wrong:?}");
        }
    }
}
