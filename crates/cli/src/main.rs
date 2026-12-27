//! The `kennel` command.

mod args;
mod commands;
mod doctor;
mod exit;
mod launch;
mod output;
mod watch;
mod wiring;

use std::{
    env,
    io::{self, Write},
    path::PathBuf,
    process::ExitCode,
};

use clap::Parser;

use crate::{
    args::Args,
    output::page::{Look, Page, write},
};

fn main() -> ExitCode {
    // Asked at once, because an update may replace the program while it runs.
    let program = env::current_exe().map_or_else(|_| PathBuf::from("/usr/bin/kennel"), wiring::without_mark);
    let args = Args::parse();
    let mut page = Page::new(Look::of_stdout());
    let result = commands::run(args, program, &mut page);
    // What was done is said, also when the rest went wrong.
    let written = write(page.text()).map(|_| ());
    match result.and(written) {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => {
            // Nobody is left to tell when this fails, too.
            let _ = writeln!(io::stderr(), "{failure}");
            failure.exit.into()
        }
    }
}
