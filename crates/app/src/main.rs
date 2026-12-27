//! The Pup Kennel window.

#[cfg(feature = "demo")]
mod demo;
mod messages;
mod present;
mod shell;
mod window;

#[allow(clippy::all, clippy::pedantic, clippy::unwrap_used, missing_docs)]
mod ui {
    slint::include_modules!();
}

use std::{
    env,
    error::Error,
    fs,
    path::PathBuf,
    process::ExitCode,
    sync::{Arc, mpsc},
    thread,
};

use kennel_core::{
    engine::{Kennel, Monitor},
    paths::Paths,
    store::ProjectStore,
    traits::{Supervisor, SystemClock},
};
use kennel_probe::{KernelProbe, current_uid};
use kennel_runner::{PidfdTerminator, SystemdSupervisor};

use shell::instance::{Claim, claim};

fn main() -> ExitCode {
    let argument = env::args().nth(1);
    #[cfg(feature = "demo")]
    if argument.as_deref() == Some("--demo") {
        return demo::main(env::args().skip(2));
    }
    if argument.as_deref() == Some("--version") {
        println!("pup-kennel {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    match open() {
        Ok(()) => ExitCode::SUCCESS,
        Err(problem) => {
            eprintln!("{problem}");
            ExitCode::FAILURE
        }
    }
}

fn open() -> Result<(), Box<dyn Error>> {
    let paths = Paths::from_env()?;
    // The app can be started again before this window is there.
    let (show, shown) = mpsc::channel();
    let guard = match claim(&paths, move || {
        let _ = show.send(());
    }) {
        Ok(Claim::First(guard)) => Some(guard),
        Ok(Claim::Second) => return Ok(()),
        // Two windows are better than none.
        Err(_) => None,
    };
    if ["WAYLAND_DISPLAY", "WAYLAND_SOCKET", "DISPLAY"].iter().all(|name| env::var_os(name).is_none()) {
        return Err("There is no desktop here to open a window on. In a terminal, use `kennel`".into());
    }
    let uid = current_uid();
    // Linux names the folder of a process without links, so a home folder that is one would match nothing.
    let home = fs::canonicalize(&paths.home).unwrap_or_else(|_| paths.home.clone());
    let supervisor: Arc<dyn Supervisor> = Arc::new(SystemdSupervisor::new(&paths, kennel_program()));
    let kennel = Kennel::new(
        ProjectStore::new(&paths.store),
        Arc::clone(&supervisor),
        Arc::new(PidfdTerminator),
        Box::new(KernelProbe::new()?.for_rare_looks()),
        Box::new(SystemClock::default()),
        uid,
        home.clone(),
    );
    let store = ProjectStore::new(&paths.store);
    let monitor = Monitor::new(Box::new(KernelProbe::new()?), supervisor, store, uid, home.clone());
    let options = window::Options { home: home.clone() };
    let mut unfinished = None;
    let start = |emit: window::Emit| {
        let to_front = Arc::clone(&emit);
        thread::spawn(move || shown.iter().for_each(|()| to_front(messages::Event::Show)));
        let (requests, tasks) = shell::worker::spawn(Arc::new(kennel), monitor, home, emit);
        unfinished = Some(tasks);
        requests
    };
    let result = window::run(start, options);
    // The app can be opened again while the last tasks are being done.
    drop(guard);
    if let Some(tasks) = unfinished {
        tasks.wait();
    }
    Ok(result?)
}

/// The command beside this program, for systemd to run. After an update, the path of a running program ends
/// in ` (deleted)`.
fn kennel_program() -> PathBuf {
    env::current_exe().unwrap_or_else(|_| PathBuf::from("/usr/bin/pup-kennel")).with_file_name("kennel")
}
