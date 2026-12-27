//! What somebody can type.

use clap::{Args as Options, Parser, Subcommand};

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
