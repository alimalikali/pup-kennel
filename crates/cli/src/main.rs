//! The `kennel` command.

mod args;
mod commands;
mod exit;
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
    output::page::{Look, Page},
};

fn main() -> ExitCode {
    // Asked at once, because an update may replace the program while it runs.
    let program = env::current_exe().map_or_else(|_| PathBuf::from("/usr/bin/kennel"), wiring::without_mark);
    let args = Args::parse();
    let mut page = Page::new(Look::of_stdout());
    let result = commands::run(args, program, &mut page);
    let shown = print(page.text());
    match result {
        Err(failure) => {
            // Nobody is left to tell when this fails, too.
            let _ = writeln!(io::stderr(), "{failure}");
            failure.exit.into()
        }
        Ok(()) if shown.is_err() => ExitCode::FAILURE,
        Ok(()) => ExitCode::SUCCESS,
    }
}

/// Write everything in one go. Whoever reads only the beginning, as `head` does, has what they want.
fn print(text: &str) -> io::Result<()> {
    let mut stdout = io::stdout().lock();
    match stdout.write_all(text.as_bytes()).and_then(|()| stdout.flush()) {
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        written => written,
    }
}
