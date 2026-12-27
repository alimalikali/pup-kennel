//! Tries every action on a real systemd, with real projects, and prints one line per check.
//!
//! Needs a user session of systemd and python3. `tests/vm/run.sh` gives it a fresh Ubuntu. The program
//! is its own `kennel`: systemd starts it again as the watcher.

#![allow(clippy::unwrap_used, reason = "a machine that can't even do that is a failed check too")]

use std::{
    env, fs, io,
    io::{Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command, ExitCode},
    sync::atomic::{AtomicU32, Ordering},
    thread,
    time::{Duration, Instant},
};

use kennel_core::{
    ExitReason, Project, ProjectId, Unit, Verdict,
    paths::Paths,
    traits::{Stop, Supervisor, SupervisorError},
};
use kennel_runner::{SystemdSupervisor, WatcherLock};

/// How long something may take here. Emulated machines are slow.
const LONG: Duration = Duration::from_secs(60);

/// How long something may take here that needs milliseconds on a laptop. When systemd does not answer,
/// it takes longer.
const MOMENT: Duration = Duration::from_secs(4);

static CHECKED: AtomicU32 = AtomicU32::new(0);
static FAILED: AtomicU32 = AtomicU32::new(0);

fn main() -> ExitCode {
    let paths = Paths::from_env().unwrap();
    let kennel = env::current_exe().unwrap();
    let supervisor = SystemdSupervisor::new(&paths, kennel);
    let words: Vec<String> = env::args().skip(1).collect();
    match words.first().map(String::as_str) {
        Some("watch") => {
            watch(&paths, &supervisor);
            return ExitCode::SUCCESS;
        }
        Some("wake") => {
            wake_all(&supervisor);
            return ExitCode::SUCCESS;
        }
        _ => {}
    }
    let desk = Desk::new(paths, supervisor);
    for word in &words {
        check(PARTS.iter().any(|(name, _)| word == name), format!("there is a part \"{word}\""));
    }
    for (name, part) in PARTS {
        if words.is_empty() || words.iter().any(|word| word == name) {
            println!("-- {name}");
            part(&desk);
        }
    }
    let failed = FAILED.load(Ordering::Relaxed);
    println!("{failed} of {} checks failed", CHECKED.load(Ordering::Relaxed));
    if failed == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

/// Checks that belong together, by the name that runs only them.
type Part = (&'static str, fn(&Desk));

const PARTS: &[Part] = &[
    ("doctor", doctor),
    ("command", command_and_environment),
    ("input", input_never_ends),
    ("server", serves_and_stops),
    ("children", stops_every_child),
    ("stubborn", forces_what_does_not_end),
    ("failures", tells_how_a_run_ended),
    ("start", says_why_a_start_failed),
    ("sleep", sleeps_and_wakes),
    ("busy", copes_with_a_busy_laptop),
    ("watcher", nothing_sleeps_unattended),
    ("reload", survives_a_reload),
    ("memory", gives_memory_back),
    ("speed", is_fast),
];

/// Print a check, and count it when it failed.
fn check(good: bool, what: impl AsRef<str>) {
    println!("{} {}", if good { "ok    " } else { "FAILED" }, what.as_ref());
    CHECKED.fetch_add(1, Ordering::Relaxed);
    if !good {
        FAILED.fetch_add(1, Ordering::Relaxed);
    }
}

/// The same for something that must not take longer than a [`MOMENT`].
fn check_quick(good: bool, took: Duration, what: impl AsRef<str>) {
    check(good && took < MOMENT, what);
}

/// Wait until something is true.
fn soon(mut happens: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < LONG {
        if happens() {
            return true;
        }
        thread::sleep(Duration::from_millis(5));
    }
    false
}

fn timed<T>(action: impl FnOnce() -> T) -> (T, Duration) {
    let start = Instant::now();
    let answer = action();
    (answer, start.elapsed())
}

/// How long something takes when it is not disturbed.
fn middle(mut action: impl FnMut()) -> Duration {
    let mut times: Vec<Duration> = (0..200).map(|_| timed(&mut action).1).collect();
    times.sort_unstable();
    times[100]
}

/// Folders for the projects, and the supervisor under test.
struct Desk {
    paths: Paths,
    supervisor: SystemdSupervisor,
    folder: PathBuf,
}

impl Desk {
    fn new(paths: Paths, supervisor: SystemdSupervisor) -> Self {
        let folder = paths.home.join("a project's folder, with $HOME and %h");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("server.py"), SERVER).unwrap();
        Self { paths, supervisor, folder }
    }

    fn project(&self, id: &str, command: impl Into<String>) -> Project {
        Project {
            id: id.parse().unwrap(),
            name: format!("The \"{id}\" project"),
            dir: self.folder.clone(),
            command: command.into(),
            port: None,
            auto_sleep_minutes: None,
        }
    }

    fn start(&self, id: &str, command: impl Into<String>) -> ProjectId {
        let project = self.project(id, command);
        if let Err(error) = self.supervisor.start(&project) {
            check(false, format!("{id} starts: {error}"));
        }
        project.id
    }

    /// Start a server and wait until it answers.
    fn serve(&self, id: &str, options: &str) -> (ProjectId, u16) {
        let port = free_port();
        let id = self.start(id, format!("python3 server.py {port} {options}"));
        check(soon(|| answers(port, Duration::from_secs(5))), format!("{id} answers on its port"));
        (id, port)
    }

    fn stop(&self, id: &ProjectId) {
        if let Err(error) = self.supervisor.stop(id, Stop::Now) {
            check(false, format!("{id} stops: {error}"));
        }
    }

    fn unit(&self, id: &ProjectId) -> Option<Unit> {
        self.supervisor.units().unwrap().into_iter().find(|unit| unit.project == *id)
    }

    fn log(&self, id: &ProjectId) -> String {
        self.supervisor.log_tail(id, 1000).unwrap().join("\n")
    }

    /// Wait until a run has ended and say why, if it did not end well.
    fn end(&self, id: &ProjectId) -> Option<ExitReason> {
        soon(|| self.unit(id).is_none());
        let failure = || self.supervisor.failures().unwrap().into_iter().find(|exit| exit.project == *id);
        // systemd notices the end a moment after the processes are gone.
        thread::sleep(Duration::from_millis(500));
        failure().map(|exit| exit.reason)
    }
}

/// A web server that says who it is, in one process or with helpers.
const SERVER: &str = r#"
import http.server, os, signal, subprocess, sys
port, options = int(sys.argv[1]), sys.argv[2:]
if "memory" in options:
    keep = bytearray(os.urandom(1 << 20) * 150)
if "helpers" in options:
    for session in (False, True):
        subprocess.Popen(["sleep", "1000"], start_new_session=session)
if "stubborn" in options:
    signal.signal(signal.SIGTERM, signal.SIG_IGN)
class Answer(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200); self.send_header("Content-Length", "2"); self.end_headers()
        self.wfile.write(b"ok")
    def log_message(self, *args): pass
http.server.HTTPServer(("127.0.0.1", port), Answer).serve_forever()
"#;

fn free_port() -> u16 {
    TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap().local_addr().unwrap().port()
}

/// Whether a server answers a request in time.
fn answers(port: u16, limit: Duration) -> bool {
    let ask = || -> io::Result<String> {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port))?;
        stream.set_read_timeout(Some(limit))?;
        stream.write_all(b"GET / HTTP/1.0\r\n\r\n")?;
        let mut answer = String::new();
        stream.read_to_string(&mut answer)?;
        Ok(answer)
    };
    ask().is_ok_and(|answer| answer.ends_with("ok"))
}

/// Ask systemd with its own program, to compare.
fn systemctl(words: &[&str]) -> String {
    let output = Command::new("systemctl").arg("--user").args(words).output().unwrap();
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

fn is_alive(pid: u32) -> bool {
    fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|line| !line.contains(") Z "))
}

fn doctor(desk: &Desk) {
    let checks = kennel_runner::checks(&desk.paths);
    for found in &checks {
        println!("       {}: {:?}. {}", found.what, found.verdict, found.note);
    }
    check(
        !checks.iter().any(|check| check.verdict == Verdict::Missing),
        "nothing that Kennel needs is missing",
    );
    // An app that stays open may ask again and again.
    let threads = || fs::read_dir("/proc/self/task").unwrap().count();
    let before = threads();
    kennel_runner::checks(&desk.paths);
    let ended = soon(|| threads() <= before);
    check(ended, format!("asking again leaves no threads behind: {before}, then {}", threads()));
}

fn command_and_environment(desk: &Desk) {
    let startup = "echo hello\nexport FROM_SHELL='a  $HOME \"b\" %h' CLAUDECODE=1\n";
    fs::write(desk.paths.home.join(".bashrc"), startup).unwrap();
    fs::write(desk.paths.home.join(".bash_profile"), ". ~/.bashrc").unwrap();
    let command = "echo ${HOME} $HOME %h 'a  b' \"$FROM_SHELL\" ${CLAUDECODE-none} ${INVOCATION_ID-none}\n\
                   echo \"$PWD\"; sleep 1";
    let project = desk.project("words", command);
    let started = desk.supervisor.start(&project);
    check(started.is_ok(), format!("a project starts: {started:?}"));
    let again = desk.supervisor.start(&project);
    check(matches!(again, Err(SupervisorError::AlreadyRunning(_))), "it does not start twice");
    let home = desk.paths.home.display();
    let expected = format!("{home} {home} %h a  b a  $HOME \"b\" %h none none\n{}", desk.folder.display());
    let shown = soon(|| desk.log(&project.id) == expected);
    check(shown, format!("command and environment arrive unchanged:\n{}", desk.log(&project.id)));
    let description = systemctl(&["show", "--property=Description", "--value", "kennel-words.service"]);
    check(description.contains("The \"words\" project"), format!("systemd shows the name: {description}"));
    check(desk.end(&project.id).is_none(), "a run that ended well is no failure");
    let left = systemctl(&["list-units", "--all", "--no-legend", "kennel-*"]);
    check(left.is_empty(), format!("nothing is left of it: {left}"));
}

fn input_never_ends(desk: &Desk) {
    let id = desk.start("input", "cat; echo ended");
    thread::sleep(Duration::from_secs(1));
    check(desk.unit(&id).is_some_and(|unit| !unit.pids.is_empty()), "a program that reads its input waits");
    check(desk.log(&id).is_empty(), "its input does not end");
    desk.stop(&id);
}

fn serves_and_stops(desk: &Desk) {
    let (id, port) = desk.serve("server", "");
    let unit = desk.unit(&id);
    check(
        unit.as_ref().is_some_and(|unit| !unit.frozen && unit.cgroup_id > 0),
        format!("it is seen: {unit:?}"),
    );
    let (stopped, took) = timed(|| desk.supervisor.stop(&id, Stop::Gently));
    let ended = stopped.is_ok() && desk.unit(&id).is_none();
    check_quick(ended, took, format!("it stops in {took:?}: {stopped:?}"));
    check(!answers(port, LONG), "its port is free");
    check(desk.end(&id).is_none(), "a run that was stopped is no failure");
    let again = desk.supervisor.stop(&id, Stop::Gently);
    check(matches!(again, Err(SupervisorError::NotRunning(_))), "it can't be stopped again");
    let start = |port| desk.start("server", format!("python3 server.py {port}"));
    start(port);
    check(soon(|| answers(port, LONG)), "it starts again on the same port");
    let ((), took) = timed(|| desk.stop(&id));
    start(port);
    check(soon(|| answers(port, LONG)), "it starts right after it was stopped");
    check_quick(desk.unit(&id).is_some(), took, format!("and is seen again. Forcing it took {took:?}"));
    desk.stop(&id);
}

fn stops_every_child(desk: &Desk) {
    for how in [Stop::Gently, Stop::Now] {
        let (id, _) = desk.serve("family", "helpers");
        let pids = desk.unit(&id).map(|unit| unit.pids).unwrap_or_default();
        check(pids.len() >= 3, format!("helpers in other sessions belong to it: {pids:?}"));
        let stopped = desk.supervisor.stop(&id, how);
        let left: Vec<u32> = pids.into_iter().filter(|pid| is_alive(*pid)).collect();
        check(stopped.is_ok() && left.is_empty(), format!("{how:?} leaves nothing: {stopped:?} {left:?}"));
    }
}

fn forces_what_does_not_end(desk: &Desk) {
    let (id, _) = desk.serve("stubborn", "stubborn");
    let (stopped, took) = timed(|| desk.supervisor.stop(&id, Stop::Gently));
    check(stopped.is_ok() && desk.unit(&id).is_none(), format!("it is forced: {stopped:?}"));
    check((4..12).contains(&took.as_secs()), format!("after five seconds: {took:?}"));
    let (id, _) = desk.serve("stubborn", "stubborn");
    let (stopped, took) = timed(|| desk.supervisor.stop(&id, Stop::Now));
    check_quick(stopped.is_ok(), took, format!("or at once: {took:?} {stopped:?}"));
    let (id, _) = desk.serve("stubborn", "stubborn");
    let (both, took) = timed(|| {
        thread::scope(|scope| {
            let gently = scope.spawn(|| desk.supervisor.stop(&id, Stop::Gently));
            thread::sleep(Duration::from_millis(500));
            [desk.supervisor.stop(&id, Stop::Now), gently.join().unwrap()]
        })
    });
    let ended = both.iter().all(Result::is_ok) && desk.unit(&id).is_none() && desk.end(&id).is_none();
    check_quick(ended, took, format!("or when patience is over: {took:?} {both:?}"));
}

fn tells_how_a_run_ended(desk: &Desk) {
    let code = desk.start("code", "echo oops; exit 3");
    let reason = desk.end(&code);
    check(reason == Some(ExitReason::Code(3)), format!("an exit code is told: {reason:?}"));
    let signal = desk.start("signal", "kill -SEGV $$");
    let reason = desk.end(&signal);
    check(reason == Some(ExitReason::Signal(11)), format!("a signal is told: {reason:?}"));
    let again = desk.start("code", "echo better; sleep 100");
    check(soon(|| desk.log(&again) == "better"), "it starts again after a failure");
    let names: Vec<_> = desk.supervisor.failures().unwrap().into_iter().map(|exit| exit.project).collect();
    check(names == [signal.clone()], format!("and the old failure is forgotten: {names:?}"));
    desk.stop(&again);
    desk.supervisor.forget(&signal).unwrap();
    check(desk.supervisor.failures().unwrap().is_empty(), "a removed project has no failure");
    check(!desk.supervisor.log_path(&signal).exists(), "and no log");
}

fn says_why_a_start_failed(desk: &Desk) {
    let failed = desk.start("again", "exit 1");
    desk.end(&failed);
    let mut project = desk.project("again", "echo fine; sleep 100");
    project.dir = desk.folder.join("missing");
    let error = desk.supervisor.start(&project);
    check(
        matches!(error, Err(SupervisorError::File { .. })),
        format!("a missing folder is named: {error:?}"),
    );
    project.dir = desk.folder.join("server.py");
    let error = desk.supervisor.start(&project);
    check(matches!(error, Err(SupervisorError::File { .. })), format!("a file is no folder: {error:?}"));
    // Unreadable folders can only be found out by systemd.
    project.dir.clone_from(&desk.folder);
    let log = desk.supervisor.log_path(&project.id);
    fs::remove_file(&log).unwrap();
    fs::create_dir(&log).unwrap();
    let error = desk.supervisor.start(&project);
    check(matches!(error, Err(SupervisorError::File { .. })), format!("a broken log is named: {error:?}"));
    fs::remove_dir(&log).unwrap();
    let started = desk.supervisor.start(&project);
    check(
        started.is_ok() && soon(|| desk.log(&project.id) == "fine"),
        format!("then it starts: {started:?}"),
    );
    desk.stop(&project.id);
}

fn sleeps_and_wakes(desk: &Desk) {
    let (id, port) = desk.serve("sleeper", "helpers");
    let used = |desk: &Desk| desk.unit(&id).map_or(0, |unit| unit.cpu_usec);
    let (slept, took) = timed(|| desk.supervisor.sleep(&id));
    let asleep = slept.is_ok() && desk.unit(&id).is_some_and(|unit| unit.frozen);
    check_quick(asleep, took, format!("it sleeps after {took:?}: {slept:?}"));
    let before = used(desk);
    check(!answers(port, Duration::from_secs(1)), "nobody answers");
    check(used(desk) == before, "it uses no processor time");
    let again = desk.supervisor.sleep(&id);
    check(again.is_ok(), format!("putting it to sleep twice is fine: {again:?}"));
    let (woke, took) = timed(|| desk.supervisor.wake(&id));
    let awake = woke.is_ok() && desk.unit(&id).is_some_and(|unit| !unit.frozen);
    check_quick(awake, took, format!("it wakes after {took:?}: {woke:?}"));
    check(answers(port, LONG), "it answers again");
    let again = desk.supervisor.wake(&id);
    check(again.is_ok(), format!("waking it twice is fine: {again:?}"));
    for how in [Stop::Gently, Stop::Now] {
        desk.supervisor.sleep(&id).unwrap();
        let pids = desk.unit(&id).map(|unit| unit.pids).unwrap_or_default();
        let (stopped, took) = timed(|| desk.supervisor.stop(&id, how));
        let left: Vec<u32> = pids.into_iter().filter(|pid| is_alive(*pid)).collect();
        let ended = stopped.is_ok() && left.is_empty();
        check_quick(ended, took, format!("asleep, {how:?} ends it in {took:?}: {stopped:?} {left:?}"));
        check(desk.end(&id).is_none(), "and that is no failure");
        desk.serve("sleeper", "helpers");
    }
    desk.stop(&id);
    let nobody = [desk.supervisor.sleep(&id), desk.supervisor.wake(&id)];
    let both = nobody.iter().all(|answer| matches!(answer, Err(SupervisorError::NotRunning(_))));
    check(both, format!("what does not run can't sleep or wake: {nobody:?}"));
}

/// Keeps processors busy until it is dropped.
struct Work(Vec<Child>);

impl Work {
    /// `cores` is a list as `taskset` takes it.
    fn on(cores: &str, how_many: usize) -> Self {
        // It ends with this program, whatever happens here.
        let work = ["-c", cores, "sh", "-c", "while kill -0 $PPID; do :; done"];
        Self((0..how_many).map(|_| Command::new("taskset").args(work).spawn().unwrap()).collect())
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        for child in &mut self.0 {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn copes_with_a_busy_laptop(desk: &Desk) {
    tells_how_a_short_run_ended(desk);
    forces_what_ends_slowly(desk);
}

/// A command with a typing mistake ends at once, and systemd may see its end before its start.
fn tells_how_a_short_run_ended(desk: &Desk) {
    let cores = thread::available_parallelism().unwrap().get();
    let work = Work::on(&format!("0-{}", cores - 1), 3 * cores);
    let mut ends = Vec::new();
    for _ in 0..8 {
        let id = desk.start("typo", "exit 7");
        ends.push(desk.end(&id));
    }
    drop(work);
    let same = ends.iter().all(|end| *end == Some(ExitReason::Code(7)));
    check(same, format!("the code of a very short run is told: {ends:?}"));
    desk.supervisor.forget(&"typo".parse().unwrap()).unwrap();
}

/// Forced processes take a while to end. systemd may never answer a request about a project that ends at
/// that moment.
fn forces_what_ends_slowly(desk: &Desk) {
    let work = Work::on("0", 4);
    let command = "exec taskset -c 0 chrt --idle 0 sh -c 'sleep 1000 & sleep 1000 & wait'";
    let mut slowest = Duration::ZERO;
    for _ in 0..5 {
        let id = desk.start("patient", command);
        desk.supervisor.sleep(&id).unwrap();
        slowest = slowest.max(timed(|| desk.supervisor.stop(&id, Stop::Now).unwrap()).1);
    }
    check_quick(true, slowest, format!("asleep, Now takes at most {slowest:?} in 5 tries"));
    // Somebody else wakes it, or puts it to sleep, at the same moment.
    for wakes in [true, false] {
        let mut slowest = Duration::ZERO;
        let mut answers = Vec::new();
        for delay in [0, 200, 400, 800, 1600].map(Duration::from_micros) {
            let id = desk.start("patient", command);
            if wakes {
                desk.supervisor.sleep(&id).unwrap();
            }
            let (answer, took) = thread::scope(|scope| {
                scope.spawn(|| desk.supervisor.stop(&id, Stop::Now).unwrap());
                thread::sleep(delay);
                timed(|| if wakes { desk.supervisor.wake(&id) } else { desk.supervisor.sleep(&id) })
            });
            slowest = slowest.max(took);
            answers.push(answer);
        }
        let fine =
            answers.iter().all(|answer| matches!(answer, Ok(()) | Err(SupervisorError::NotRunning(_))));
        let call = if wakes { "wake" } else { "sleep" };
        check_quick(fine, slowest, format!("and {call} meanwhile takes at most {slowest:?}: {answers:?}"));
    }
    drop(work);
}

/// The process of the watcher, as systemd knows it.
fn watcher() -> Option<u32> {
    let pid = systemctl(&["show", "--property=MainPID", "--value", "pup-kennel-watch.service"]);
    pid.parse().ok().filter(|pid| *pid != 0)
}

fn nothing_sleeps_unattended(desk: &Desk) {
    let (one, port) = desk.serve("one", "");
    let (two, _) = desk.serve("two", "");
    // Two at once, while the watcher that is there ends whenever nothing sleeps.
    for round in 0..5 {
        let answers = thread::scope(|scope| {
            let both = [&one, &two].map(|id| scope.spawn(|| desk.supervisor.sleep(id)));
            both.map(|call| call.join().unwrap())
        });
        let asleep = [&one, &two].iter().all(|id| desk.unit(id).is_some_and(|unit| unit.frozen));
        check(
            answers.iter().all(Result::is_ok) && asleep && watcher().is_some(),
            format!("round {round}: both sleep, and somebody watches: {answers:?}"),
        );
        for id in [&one, &two] {
            desk.supervisor.wake(id).unwrap();
        }
        // Sometimes right before the watcher ends, sometimes in the middle, sometimes after.
        thread::sleep(Duration::from_millis(round * 60));
    }
    check(soon(|| watcher().is_none()), "the watcher ends when nothing sleeps");
    desk.supervisor.sleep(&one).unwrap();
    let first = watcher();
    check(first.is_some() && desk.unit(&one).is_some_and(|unit| unit.frozen), "it comes back");
    Command::new("kill").arg("-KILL").arg(first.unwrap_or(0).to_string()).status().unwrap();
    check(
        soon(|| desk.unit(&one).is_some_and(|unit| !unit.frozen)),
        "a watcher that is killed wakes everybody",
    );
    check(answers(port, LONG), "and the project answers");
    check(soon(|| desk.supervisor.sleep(&one).is_ok()), "it can sleep again after that");
    check(watcher().is_some_and(|pid| Some(pid) != first), "with a new watcher");
    desk.supervisor.wake(&one).unwrap();
    let broken = SystemdSupervisor::new(&desk.paths, Path::new("/bin/false").into());
    check(soon(|| watcher().is_none()), "the watcher ends again");
    let (answer, took) = timed(|| broken.sleep(&one));
    let awake = desk.unit(&one).is_some_and(|unit| !unit.frozen);
    check(
        matches!(answer, Err(SupervisorError::NoWatcher(_))) && awake,
        format!("without a watcher nothing sleeps, told after {took:?}: {answer:?}"),
    );
    let gone = SystemdSupervisor::new(&desk.paths, Path::new("/nowhere/kennel").into());
    let answer = gone.sleep(&one);
    let awake = desk.unit(&one).is_some_and(|unit| !unit.frozen);
    check(
        matches!(answer, Err(SupervisorError::NoWatcher(_))) && awake,
        format!("nor without the program: {answer:?}"),
    );
    let slept = desk.supervisor.sleep(&one);
    check(slept.is_ok(), format!("and then it works again: {slept:?}"));
    desk.stop(&one);
    desk.stop(&two);
}

fn survives_a_reload(desk: &Desk) {
    let (id, port) = desk.serve("reload", "");
    systemctl(&["daemon-reload"]);
    let slept = desk.supervisor.sleep(&id);
    check(slept.is_ok(), format!("it sleeps after systemd read its files again: {slept:?}"));
    systemctl(&["daemon-reload"]);
    let woke = desk.supervisor.wake(&id);
    check(woke.is_ok() && answers(port, LONG), format!("and wakes after that: {woke:?}"));
    let stopped = desk.supervisor.stop(&id, Stop::Gently);
    check(stopped.is_ok() && desk.unit(&id).is_none(), format!("and stops: {stopped:?}"));
    check(desk.end(&id).is_none(), "and that is no failure");
}

fn gives_memory_back(desk: &Desk) {
    let (id, port) = desk.serve("memory", "memory");
    let before = desk.unit(&id).map_or(0, |unit| unit.memory);
    if before == 0 {
        println!("       skipped, because this machine does not count memory");
        return desk.stop(&id);
    }
    desk.supervisor.reclaim(&id).unwrap();
    thread::sleep(Duration::from_millis(500));
    let awake = desk.unit(&id).map_or(0, |unit| unit.swapped);
    check(awake < 10 << 20, format!("nothing is taken from a project that is awake: {awake}"));
    desk.supervisor.sleep(&id).unwrap();
    let ((), took) = timed(|| desk.supervisor.reclaim(&id).unwrap());
    let numbers = || desk.unit(&id).map(|unit| (unit.memory, unit.swapped));
    if has_reclaim() {
        let gone = |(memory, swapped)| memory < before / 3 && swapped > before / 2;
        let given = soon(|| numbers().is_some_and(gone));
        let what = format!("memory goes to swap, asked in {took:?}: {before} to {:?}", numbers());
        check_quick(given, took, what);
    } else {
        let stays = numbers().is_some_and(|(memory, _)| memory > before / 2);
        check(stays, format!("this Linux can't give memory back, so it stays: {before} to {:?}", numbers()));
    }
    let (woke, took) = timed(|| {
        desk.supervisor.wake(&id).unwrap();
        answers(port, LONG)
    });
    check_quick(woke, took, format!("it wakes and answers after {took:?}"));
    desk.stop(&id);
}

/// Linux 5.19 and newer can be asked to give memory back.
fn has_reclaim() -> bool {
    let uid = fs::metadata("/proc/self").map(|facts| std::os::unix::fs::MetadataExt::uid(&facts)).unwrap();
    Path::new(&format!("/sys/fs/cgroup/user.slice/user-{uid}.slice/memory.reclaim")).exists()
}

fn is_fast(desk: &Desk) {
    let ids: Vec<ProjectId> =
        (0..10).map(|n| desk.start(&format!("many-{n}"), "sleep 1000 & sleep 1000 & wait")).collect();
    let took = middle(|| drop(desk.supervisor.units().unwrap()));
    let limit = if env::var_os("KENNEL_SLOW").is_some() { 10_000 } else { 300 };
    check(took.as_micros() < limit, format!("reading {} projects takes {took:?}", ids.len()));
    // Two files that every machine has, to compare a slow machine with a real one.
    let own = fs::read_to_string("/proc/self/cgroup").unwrap();
    let own = own.lines().find_map(|line| line.strip_prefix("0::/")).unwrap();
    let own = Path::new("/sys/fs/cgroup").join(own);
    for file in [Path::new("/proc/self/stat"), &own.join("memory.stat"), &own.join("cgroup.events")] {
        println!("       reading {} takes {:?}", file.display(), middle(|| drop(fs::read(file))));
    }
    let mut forced: Vec<Duration> = ids.iter().map(|id| timed(|| desk.stop(id)).1).collect();
    forced.sort_unstable();
    println!("       forcing a project takes {:?}", forced[5]);
}

/// A small stand-in for `kennel watch`: it only looks whether something sleeps.
fn watch(paths: &Paths, supervisor: &SystemdSupervisor) {
    let Some(mut lock) = WatcherLock::take(paths).unwrap() else { return };
    let sleeps = || supervisor.units().unwrap().iter().any(|unit| unit.frozen);
    loop {
        let mut idle = Instant::now();
        while idle.elapsed() < Duration::from_millis(200) {
            thread::sleep(Duration::from_millis(20));
            if sleeps() {
                idle = Instant::now();
            }
        }
        if lock.try_exit(|| !sleeps()) {
            return;
        }
    }
}

/// A small stand-in for `kennel wake --all`.
fn wake_all(supervisor: &SystemdSupervisor) {
    for unit in supervisor.units().unwrap() {
        supervisor.wake(&unit.project).unwrap();
    }
}
