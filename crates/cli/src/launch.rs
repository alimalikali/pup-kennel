//! Starts other programs in a session of their own, so that they outlive this terminal.

use std::{
    ffi::OsStr,
    io,
    process::{Command, ExitStatus, Stdio},
    thread,
    time::{Duration, Instant},
};

/// What `setsid` answers when there is no such program.
const NO_PROGRAM: i32 = 127;

/// What became of a program shortly after its start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Launched {
    /// It runs, or did its work already.
    Well,
    /// It ended with an error.
    Badly,
    /// There is no such program.
    Missing,
}

/// Start a program and watch it for a while, because some say only later that they can't work.
pub fn launch(program: &OsStr, argument: Option<&str>, patience: Duration) -> io::Result<Launched> {
    let mut command = Command::new("setsid");
    command.arg(program).args(argument);
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let mut child = command.spawn()?;
    let start = Instant::now();
    while start.elapsed() < patience {
        if let Some(status) = child.try_wait()? {
            return Ok(judge(status));
        }
        thread::sleep(Duration::from_millis(5));
    }
    Ok(Launched::Well)
}

fn judge(status: ExitStatus) -> Launched {
    match status.code() {
        Some(0) => Launched::Well,
        Some(NO_PROGRAM) => Launched::Missing,
        _ => Launched::Badly,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONG: Duration = Duration::from_secs(20);

    #[test]
    fn says_how_the_start_went() {
        let try_it = |program: &str, argument| launch(program.as_ref(), argument, LONG).unwrap();
        assert_eq!(try_it("true", None), Launched::Well);
        assert_eq!(try_it("false", None), Launched::Badly);
        assert_eq!(try_it("/no/such/program", None), Launched::Missing);
    }

    #[test]
    fn does_not_wait_for_a_program_that_stays() {
        let start = Instant::now();
        let launched = launch("sleep".as_ref(), Some("2"), Duration::from_millis(20)).unwrap();
        assert_eq!(launched, Launched::Well);
        assert!(start.elapsed() < Duration::from_secs(1), "{:?}", start.elapsed());
    }
}
