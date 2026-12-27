//! Runs a login shell once and reads the environment it gives to commands.

use std::{
    collections::{BTreeSet, hash_map::RandomState},
    hash::{BuildHasher, Hasher},
    os::fd::AsFd,
    path::Path,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use kennel_core::traits::Terminator;
use rustix::{
    buffer::spare_capacity,
    event::{PollFd, PollFlags, Timespec, poll},
    io::{Errno, read},
};

use crate::{stat::Stat, terminator::PidfdTerminator};

/// A shell that prints more than this does not answer the question. Linux refuses to start a program
/// with an environment much larger.
const TOO_MUCH: usize = 1024 * 1024;

/// What `env -0` prints in this shell and folder. The error says what went wrong, for a project's log.
pub fn environment(shell: &Path, dir: &Path, base: &[String], limit: Duration) -> Result<Vec<u8>, String> {
    // Startup files print greetings, so the answer stands between two marks. Some startup files print
    // every command as well. That is why the command has the mark in two halves, and why it is only
    // one command: nothing can come between a mark and the answer.
    let halves = [random(), random()];
    let print = r#"printf %s%s "$0" "$1"; /usr/bin/env -0; printf %s%s "$0" "$1""#;
    let command = format!("exec /bin/sh -c '{print}' {}", halves.join(" "));
    // In a session of its own, the shell can't take over the terminal that Kennel may run in. Its
    // number stays the same: `setsid` becomes the shell.
    let mut question = Command::new("/usr/bin/setsid");
    question.arg(shell);
    if shell.file_name().is_some_and(|name| name == "bash") {
        // An interactive login shell of bash skips `.bashrc`, where nvm and others write themselves. So bash
        // does what logging in and then opening a terminal window does: it is a login shell first, and
        // becomes an interactive one.
        question.args(["-l", "-c", r#"exec "$0" "$@""#]).arg(shell).args(["-i", "-c", &command]);
    } else {
        question.args(["-l", "-i", "-c", &command]);
    }
    let mut child = question
        .current_dir(dir)
        .env_clear()
        .envs(base.iter().filter_map(|variable| variable.split_once('=')))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("Your shell did not start ({error}). {PLAIN}"))?;
    let answer = read_answer(&child, halves.concat().as_bytes(), limit);
    if answer.is_err() {
        end(&child);
    }
    // It has ended, or is about to: the mark was the last thing to print.
    let _ = child.wait();
    answer.map_err(|problem| format!("{problem} {PLAIN}"))
}

/// The second half of every problem.
const PLAIN: &str = "The command runs without your shell's settings";

/// A number that no startup file prints.
fn random() -> String {
    format!("{:016x}", RandomState::new().build_hasher().finish())
}

/// Read until the second mark. Not until the end: helpers that a startup file leaves running keep the
/// output open.
fn read_answer(child: &Child, mark: &[u8], limit: Duration) -> Result<Vec<u8>, String> {
    let silent = || "Your shell ended without an answer.".to_owned();
    let output = child.stdout.as_ref().ok_or_else(silent)?;
    let start = Instant::now();
    let mut text = Vec::new();
    while text.len() <= TOO_MUCH {
        let rest = limit.saturating_sub(start.elapsed());
        if rest.is_zero() {
            return Err(format!("Your shell did not answer within {} seconds.", limit.as_secs()));
        }
        let timeout = Timespec::try_from(rest).unwrap_or_default();
        match poll(&mut [PollFd::new(output, PollFlags::IN)], Some(&timeout)) {
            Ok(0) | Err(Errno::INTR) => continue,
            Ok(_) => {}
            Err(error) => return Err(format!("Your shell's answer could not be read ({error}).")),
        }
        text.reserve(64 * 1024);
        match read(output.as_fd(), spare_capacity(&mut text)) {
            Ok(0) => return Err(silent()),
            Ok(_) | Err(Errno::INTR) => {}
            Err(error) => return Err(format!("Your shell's answer could not be read ({error}).")),
        }
        if let Some(answer) = between(&text, mark) {
            return Ok(answer.to_vec());
        }
    }
    Err("Your shell printed too much.".into())
}

/// What stands between the first mark and the next one.
fn between<'t>(text: &'t [u8], mark: &[u8]) -> Option<&'t [u8]> {
    let find = |text: &[u8]| text.windows(mark.len()).position(|window| window == mark);
    let behind_first = text.get(find(text)? + mark.len()..)?;
    behind_first.get(..find(behind_first)?)
}

/// End a shell and everything it started, also what went into a session of its own.
fn end(shell: &Child) {
    let mut family = BTreeSet::from([shell.id()]);
    // What the first round misses was started during it, so a few rounds find everything.
    for _ in 0..5 {
        let all = Stat::all();
        let mut found = Vec::new();
        loop {
            let known = found.len();
            for stat in &all {
                let belongs = stat.key.pid == shell.id()
                    || family.contains(&stat.parent)
                    || family.contains(&stat.session);
                if belongs && !stat.ended && !found.contains(&stat.key) {
                    found.push(stat.key);
                    family.insert(stat.key.pid);
                }
            }
            if found.len() == known {
                break;
            }
        }
        if found.is_empty() {
            return;
        }
        // There is nobody to tell when one of them can't be ended.
        let _ = PidfdTerminator.terminate(&found, Duration::ZERO);
    }
}
