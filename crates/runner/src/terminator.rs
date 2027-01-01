//! Ends processes that Kennel did not start.

use std::{
    io,
    os::fd::OwnedFd,
    time::{Duration, Instant},
};

use kennel_core::{
    ProcessKey,
    traits::{TerminateError, Terminator},
};
use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    io::Errno,
    process::{Pid, PidfdFlags, Signal, pidfd_open, pidfd_send_signal, test_kill_process},
};

use crate::stat::Stat;

/// How long a process may take to vanish after it was forced. The kernel needs much less, unless a
/// broken disk holds the process.
const FORCED: Duration = Duration::from_secs(1);

/// Ends processes through handles that keep pointing at the same process, even when the kernel gives
/// its number to a new one.
#[derive(Clone, Copy, Debug, Default)]
pub struct PidfdTerminator;

impl Terminator for PidfdTerminator {
    fn terminate(&self, targets: &[ProcessKey], grace: Duration) -> Result<(), TerminateError> {
        let family = family();
        let mut left = Vec::with_capacity(targets.len());
        // Every target is looked at before the first one is asked to end, so a refusal leaves all of
        // them as they were.
        for key in targets {
            left.extend(Target::open(*key, &family)?);
        }
        for target in &left {
            target.send(Signal::TERM)?;
            // A process that was paused with Ctrl+Z sees the request only when it continues.
            target.send(Signal::CONT)?;
        }
        wait(&mut left, grace)?;
        for target in &left {
            target.send(Signal::KILL)?;
        }
        wait(&mut left, FORCED)?;
        left.first().map_or(Ok(()), |target| Err(TerminateError::Survived(target.pid)))
    }

    fn ask(&self, targets: &[ProcessKey], patience: Duration) -> Result<bool, TerminateError> {
        ask(targets, patience)
    }
}

/// Ask processes to end, and give them this much time. Forces nobody. Returns whether all have ended.
pub fn ask(targets: &[ProcessKey], patience: Duration) -> Result<bool, TerminateError> {
    let family = family();
    let mut left = Vec::with_capacity(targets.len());
    for key in targets {
        left.extend(Target::open(*key, &family)?);
    }
    for target in &left {
        target.send(Signal::TERM)?;
    }
    wait(&mut left, patience)?;
    Ok(left.is_empty())
}

/// A process that is still there and may be ended.
struct Target {
    pid: u32,
    handle: OwnedFd,
}

impl Target {
    /// `None` when the process is gone.
    fn open(key: ProcessKey, family: &[u32]) -> Result<Option<Self>, TerminateError> {
        let Some(pid) = i32::try_from(key.pid).ok().and_then(Pid::from_raw) else { return Ok(None) };
        let failed = |error: Errno| TerminateError::Kernel { pid: key.pid, source: error.into() };
        let handle = match pidfd_open(pid, PidfdFlags::empty()) {
            Ok(handle) => handle,
            // Nobody has the number, or only a thread of some process.
            Err(Errno::SRCH | Errno::INVAL | Errno::NOENT) => return Ok(None),
            Err(error) => return Err(failed(error)),
        };
        // The order matters: the handle is open, so if the start time is right now, the handle can
        // only be for the process we want.
        if Stat::read(key.pid).map(|stat| stat.key) != Some(key) {
            return Ok(None);
        }
        match test_kill_process(pid) {
            Ok(()) => {}
            Err(Errno::SRCH) => return Ok(None),
            Err(Errno::PERM) => return Err(TerminateError::NotAllowed(key.pid)),
            Err(error) => return Err(failed(error)),
        }
        if key.pid == 1 || family.contains(&key.pid) {
            let source = io::Error::other("Kennel itself runs inside it");
            return Err(TerminateError::Kernel { pid: key.pid, source });
        }
        Ok(Some(Self { pid: key.pid, handle }))
    }

    fn send(&self, signal: Signal) -> Result<(), TerminateError> {
        match pidfd_send_signal(&self.handle, signal) {
            Ok(()) | Err(Errno::SRCH) => Ok(()),
            Err(Errno::PERM) => Err(TerminateError::NotAllowed(self.pid)),
            Err(error) => Err(TerminateError::Kernel { pid: self.pid, source: error.into() }),
        }
    }
}

/// Wait until all have ended or the time is over. Keeps those that are still there.
fn wait(left: &mut Vec<Target>, time: Duration) -> Result<(), TerminateError> {
    let start = Instant::now();
    while !left.is_empty() {
        let rest = time.saturating_sub(start.elapsed());
        let timeout = Timespec::try_from(rest).unwrap_or(Timespec { tv_sec: i64::MAX, tv_nsec: 0 });
        let mut handles: Vec<_> =
            left.iter().map(|target| PollFd::new(&target.handle, PollFlags::IN)).collect();
        let ended: Vec<bool> = match poll(&mut handles, Some(&timeout)) {
            // A handle can be read once its process has ended.
            Ok(_) => handles.iter().map(|handle| !handle.revents().is_empty()).collect(),
            Err(Errno::INTR) => continue,
            Err(error) => {
                let pid = left.first().map_or(0, |target| target.pid);
                return Err(TerminateError::Kernel { pid, source: error.into() });
            }
        };
        let mut ended = ended.into_iter();
        left.retain(|_| ended.next() != Some(true));
        if rest.is_zero() {
            break;
        }
    }
    Ok(())
}

/// This process and everything it runs in: the shell, the terminal, the desktop.
fn family() -> Vec<u32> {
    let mut family = vec![std::process::id()];
    while let Some(stat) = family.last().and_then(|pid| Stat::read(*pid)) {
        if stat.parent == 0 || family.contains(&stat.parent) {
            break;
        }
        family.push(stat.parent);
    }
    family
}

#[cfg(test)]
mod tests {
    use std::{
        ffi::OsStr,
        fs,
        io::{BufRead, BufReader},
        os::unix::ffi::OsStrExt,
        process::{Child, Command, Stdio},
        time::Instant,
    };

    use super::*;

    /// A shell that runs until it is ended. It is gone when the test ends, whatever happens.
    struct Shell(Child);

    impl Shell {
        /// Runs `setup`, says so, and then does nothing.
        fn with(setup: &str) -> Self {
            Self::spawn(
                Command::new("sh")
                    .arg("-c")
                    .arg(format!("{setup}\necho ready\nwhile :; do sleep 0.02; done")),
            )
        }

        fn spawn(command: &mut Command) -> Self {
            let mut child = command.stdout(Stdio::piped()).spawn().unwrap();
            let mut line = String::new();
            BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();
            assert_eq!(line, "ready\n");
            Self(child)
        }

        /// Field 22 of the kernel's own line. The name in field 2 may contain anything, also spaces.
        fn key(&self) -> ProcessKey {
            let line = fs::read(format!("/proc/{}/stat", self.0.id())).unwrap();
            let line = String::from_utf8_lossy(&line).into_owned();
            let behind_name = &line[line.rfind(')').unwrap() + 2..];
            ProcessKey {
                pid: self.0.id(),
                start_ticks: behind_name.split(' ').nth(19).unwrap().parse().unwrap(),
            }
        }

        fn is_running(&mut self) -> bool {
            self.0.try_wait().unwrap().is_none()
        }
    }

    impl Drop for Shell {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// End these and say how long it took.
    fn end(targets: &[&Shell], grace: Duration) -> Duration {
        let keys: Vec<ProcessKey> = targets.iter().map(|shell| shell.key()).collect();
        let start = Instant::now();
        PidfdTerminator.terminate(&keys, grace).unwrap();
        start.elapsed()
    }

    const LONG: Duration = Duration::from_secs(20);

    #[test]
    fn a_process_that_obeys_ends_at_once() {
        let mut shell = Shell::with("");
        assert!(end(&[&shell], LONG) < Duration::from_secs(5));
        assert!(!shell.is_running());
    }

    #[test]
    fn processes_that_ignore_the_request_are_forced_together() {
        let mut stubborn = [Shell::with("trap '' TERM"), Shell::with("trap '' TERM")];
        let mut obedient = Shell::with("");
        let took = end(&[&stubborn[0], &obedient, &stubborn[1]], Duration::from_millis(300));
        assert!((Duration::from_millis(300)..Duration::from_secs(5)).contains(&took), "{took:?}");
        assert!(!stubborn[0].is_running() && !stubborn[1].is_running() && !obedient.is_running());
    }

    #[test]
    fn a_process_gets_time_to_clean_up() {
        let folder = tempfile::tempdir().unwrap();
        let done = folder.path().join("done");
        let mut shell = Shell::with(&format!("trap 'sleep 0.2; touch {}; exit' TERM", done.display()));
        end(&[&shell], LONG);
        assert!(!shell.is_running());
        assert!(done.exists());
    }

    #[test]
    fn a_process_paused_with_ctrl_z_cleans_up_too() {
        let folder = tempfile::tempdir().unwrap();
        let done = folder.path().join("done");
        let mut shell = Shell::with(&format!("trap 'touch {}; exit' TERM", done.display()));
        assert!(Command::new("kill").arg("-STOP").arg(shell.0.id().to_string()).status().unwrap().success());
        assert!(end(&[&shell], LONG) < Duration::from_secs(5));
        assert!(!shell.is_running());
        assert!(done.exists());
    }

    #[test]
    fn never_touches_a_process_that_got_the_number_later() {
        let mut shell = Shell::with("");
        let mut key = shell.key();
        key.start_ticks -= 1;
        PidfdTerminator.terminate(&[key], Duration::from_millis(100)).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        assert!(shell.is_running());
    }

    #[test]
    fn processes_that_are_gone_count_as_ended() {
        let shell = Shell::with("");
        let key = shell.key();
        drop(shell);
        let nobody =
            [key, ProcessKey { pid: 0, start_ticks: 0 }, ProcessKey { pid: u32::MAX, start_ticks: 0 }];
        let start = Instant::now();
        PidfdTerminator.terminate(&nobody, LONG).unwrap();
        PidfdTerminator.terminate(&[], LONG).unwrap();
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_name_with_brackets_and_other_bytes_is_no_problem() {
        let folder = tempfile::tempdir().unwrap();
        // The kernel names a process after the file that was started, here a link to the shell.
        let program = folder.path().join(OsStr::from_bytes(b"a) R 1 (\xff"));
        std::os::unix::fs::symlink("/bin/sh", &program).unwrap();
        let mut shell =
            Shell::spawn(Command::new(program).arg("-c").arg("echo ready; while :; do sleep 0.02; done"));
        end(&[&shell], LONG);
        assert!(!shell.is_running());
    }

    /// A process that somebody else started, by its number.
    fn key_of(pid: u32) -> ProcessKey {
        let line = fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
        let behind_name = &line[line.rfind(')').unwrap() + 2..];
        ProcessKey { pid, start_ticks: behind_name.split(' ').nth(19).unwrap().parse().unwrap() }
    }

    #[test]
    fn a_process_of_another_user_is_named_and_then_nothing_ends() {
        if rustix::process::geteuid().is_root() {
            println!("skipped, because root may end everything");
            return;
        }
        let mut shell = Shell::with("");
        let error = PidfdTerminator.terminate(&[shell.key(), key_of(1)], LONG).unwrap_err();
        assert!(matches!(error, TerminateError::NotAllowed(1)), "{error:?}");
        std::thread::sleep(Duration::from_millis(100));
        assert!(shell.is_running());
    }

    #[test]
    fn refuses_to_end_what_kennel_runs_in_and_then_ends_nothing() {
        let mut shell = Shell::with("");
        for pid in [1, std::process::id(), std::os::unix::process::parent_id()] {
            let error = PidfdTerminator.terminate(&[shell.key(), key_of(pid)], LONG).unwrap_err();
            assert!(error.to_string().contains(&pid.to_string()), "{error}");
        }
        std::thread::sleep(Duration::from_millis(100));
        assert!(shell.is_running());
    }
}
