//! Tab completions for shells.

use clap::{Command, CommandFactory};
use clap_complete::generate;

use crate::{
    args::{Args, Shell},
    output::page::{Page, Tone},
};

/// `kennel completions <shell>`
pub fn print(shell: Shell, page: &mut Page) {
    let shell = match shell {
        Shell::Bash => clap_complete::Shell::Bash,
        Shell::Zsh => clap_complete::Shell::Zsh,
        Shell::Fish => clap_complete::Shell::Fish,
    };
    // The completions would also offer the commands that the help leaves out.
    let all = Args::command();
    let shown = all.get_subcommands().filter(|command| !command.is_hide_set()).cloned();
    let mut kennel = Command::new("kennel").version("").disable_help_subcommand(true).subcommands(shown);
    let mut script = Vec::new();
    generate(shell, &mut kennel, "kennel", &mut script);
    page.add(&String::from_utf8_lossy(&script), Tone::Plain);
}
