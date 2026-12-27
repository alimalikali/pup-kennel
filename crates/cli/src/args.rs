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
}

#[derive(Clone, Copy, Debug, Options)]
pub struct Format {
    /// Print JSON for other programs
    #[arg(long)]
    pub json: bool,
}
