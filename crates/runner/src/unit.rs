//! What systemd is told about the units that Kennel starts.

use std::{
    env,
    fs::{File, OpenOptions},
    io, iter,
    os::fd::AsRawFd,
    path::Path,
    time::Duration,
};

use kennel_core::{Project, words};
use rustix::pipe::{PipeFlags, pipe_with};
use zbus::{Fd, Variant};

use crate::{bus::Properties, environment::REMOVED, names};

/// How long a project may take to end after it was asked to.
const TIME_TO_END: Duration = Duration::from_secs(5);
/// The same for a project with containers, which end one after the other.
const TIME_TO_END_CONTAINERS: Duration = Duration::from_secs(20);
/// How long systemd tries to start a command, for example in a folder on a network drive that is gone.
const TIME_TO_START: Duration = Duration::from_secs(8);

/// What a run of a project needs besides the project.
pub struct Run<'r> {
    pub shell: &'r str,
    pub dir: &'r str,
    pub environment: &'r [String],
    pub log: &'r str,
    pub input: &'r File,
}

/// A project's unit.
pub fn project<'p>(project: &'p Project, run: &Run<'p>) -> Properties<'p> {
    let time_to_end = if project.uses_containers() { TIME_TO_END_CONTAINERS } else { TIME_TO_END };
    vec![
        ("Description", format!("Pup Kennel: {}", words::one_line(&project.name)).into()),
        ("Slice", names::SLICE.into()),
        // Started means that the command runs, not only that a process was made for it.
        ("Type", "exec".into()),
        ("ExecStart", command(run.shell, &["-c", &project.command])),
        ("WorkingDirectory", run.dir.into()),
        ("Environment", run.environment.to_vec().into()),
        // systemd adds the environment of the user's session and some variables of its own.
        ("UnsetEnvironment", REMOVED.to_vec().into()),
        ("StandardInputFileDescriptor", Fd::from(run.input).into()),
        ("StandardOutputFileToAppend", run.log.into()),
        ("StandardErrorFileToAppend", run.log.into()),
        ("KillMode", "control-group".into()),
        ("TimeoutStartUSec", microseconds(TIME_TO_START)),
        ("TimeoutStopUSec", microseconds(time_to_end)),
        // systemd forgets a run that ended well, and keeps one that failed so that we can say why.
        ("CollectMode", "inactive".into()),
    ]
}

/// A unit for programs that run already. They leave the unit they are in.
pub fn guests(pids: &[u32]) -> Properties<'static> {
    vec![
        ("Description", "Opened by a project of Pup Kennel".into()),
        ("Slice", "app.slice".into()),
        ("PIDs", pids.to_vec().into()),
        ("CollectMode", "inactive-or-failed".into()),
    ]
}

/// The unit that wakes sleeping projects. `kennel` is the program.
pub fn watcher(kennel: &str) -> Properties<'_> {
    // The watcher must find the same files as this program. The user's session may not know where they
    // are when only a startup file of the shell says so.
    let places = ["HOME", "XDG_RUNTIME_DIR", "XDG_CONFIG_HOME", "XDG_STATE_HOME", "DBUS_SESSION_BUS_ADDRESS"];
    let places = places.into_iter().filter_map(|name| Some(format!("{name}={}", env::var(name).ok()?)));
    vec![
        ("Description", "Pup Kennel: wakes sleeping projects".into()),
        ("Slice", names::SLICE.into()),
        ("Type", "exec".into()),
        ("ExecStart", command(kennel, &["watch"])),
        // However the watcher ends, also when Linux kills it, nothing may stay asleep.
        ("ExecStopPost", command(kennel, &["wake", "--all"])),
        ("Environment", places.collect::<Vec<_>>().into()),
        ("Restart", "on-failure".into()),
        ("TimeoutStopUSec", microseconds(TIME_TO_END)),
        ("CollectMode", "inactive-or-failed".into()),
    ]
}

/// A command that reaches its program exactly as it is written here.
///
/// systemd would replace `$NAME` by a variable, and two dollars are its way to write one that it leaves
/// alone. There is a newer way, `ExecStartEx` with a flag. But systemd 249 can't read that back from its
/// own files, and then does not know any more that the unit runs.
fn command(program: &str, arguments: &[&str]) -> Variant<'static> {
    let words = iter::once(&program).chain(arguments).map(|word| word.replace('$', "$$"));
    vec![(program.to_owned(), words.collect::<Vec<_>>(), false)].into()
}

fn microseconds(time: Duration) -> Variant<'static> {
    u64::try_from(time.as_micros()).unwrap_or(u64::MAX).into()
}

/// Standard input that never ends and never says anything.
///
/// Some servers stop when their input ends. This is a pipe that is open for reading and writing at the
/// same time: the project holds the writing end itself, so it stays open after Kennel is gone.
pub fn endless_input() -> io::Result<File> {
    let (reader, _writer) = pipe_with(PipeFlags::CLOEXEC)?;
    let pipe = Path::new("/proc/self/fd").join(reader.as_raw_fd().to_string());
    OpenOptions::new().read(true).write(true).open(pipe)
}

#[cfg(test)]
mod tests {
    use std::process::{Command, Stdio};

    use super::*;

    #[test]
    fn input_stays_open_after_we_are_gone() {
        let input = endless_input().unwrap();
        let mut reader = Command::new("cat").stdin(Stdio::from(input)).spawn().unwrap();
        std::thread::sleep(Duration::from_millis(200));
        let still_waits = reader.try_wait().unwrap().is_none();
        reader.kill().unwrap();
        reader.wait().unwrap();
        assert!(still_waits);
    }
}
