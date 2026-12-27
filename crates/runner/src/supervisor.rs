//! Runs projects as services of the user's own systemd.

use std::{
    env, fs, io,
    path::{Component, Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    thread,
    time::{Duration, Instant},
};

use kennel_core::{
    Exit, ExitReason, ProcessKey, Project, ProjectId, Unit,
    paths::Paths,
    traits::{Stop, Supervisor, SupervisorError},
};
use rustix::fs::{Access, access};

use crate::{
    attendance::{Attendance, Turn},
    bus::{Bus, Refusal},
    cgroup::{Cgroups, Rest},
    containers,
    environment::ShellQuestion,
    log::Logs,
    memory, names, shell,
    stat::Stat,
    terminator, unit,
};

/// Longer than the longest time that systemd gives a project before it forces it, see [`unit`].
const GENTLY: Duration = Duration::from_secs(25);
/// How long a forced project may take to vanish. Only a broken disk makes it longer.
const FORCED: Duration = Duration::from_secs(5);
/// How long containers may take to end. Docker forces each of them after ten seconds, one after the other
/// when one needs the other.
const CONTAINERS: Duration = Duration::from_secs(35);
/// How long to wait for something that needs milliseconds, unless the laptop is very busy.
const MOMENT: Duration = Duration::from_secs(5);
/// How long a watcher may take from its start until it watches.
const WATCHER_LIMIT: Duration = Duration::from_secs(10);
/// Longer than another Kennel needs to put a project to sleep.
const TURN_LIMIT: Duration = Duration::from_secs(20);
/// Time between two looks at something that is about to happen.
const PAUSE: Duration = Duration::from_millis(5);

/// Runs projects through systemd's user manager.
///
/// Most calls wait until systemd has done its work, so make them on a thread that has time. Inside
/// asynchronous code of `zbus` they panic, because they would wait for the thread they are on.
#[derive(Debug)]
pub struct SystemdSupervisor {
    paths: Paths,
    kennel: PathBuf,
    cgroups: Cgroups,
    logs: Logs,
    attendance: Attendance,
    bus: Mutex<Option<Arc<Bus>>>,
}

impl SystemdSupervisor {
    /// `kennel` is the program that systemd runs as `kennel watch` while a project sleeps, and as
    /// `kennel wake --all` when that has ended, whatever ended it. The first one must hold a
    /// [`crate::WatcherLock`].
    ///
    /// The connection to systemd is made when it is needed first.
    pub fn new(paths: &Paths, kennel: PathBuf) -> Self {
        Self {
            paths: paths.clone(),
            kennel,
            cgroups: Cgroups::of_user(),
            logs: Logs::at(&paths.logs),
            attendance: Attendance::at(paths),
            bus: Mutex::new(None),
        }
    }

    /// The connection to systemd. A lost one is made again.
    fn bus(&self) -> Result<Arc<Bus>, SupervisorError> {
        let mut kept = self.bus.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(bus) = kept.as_ref().filter(|bus| !bus.is_closed()) {
            return Ok(Arc::clone(bus));
        }
        let session = self.paths.runtime.parent().unwrap_or(Path::new("/"));
        let bus = Bus::connect(session).map_err(|error| SupervisorError::Unavailable(Box::new(error)))?;
        Ok(Arc::clone(kept.insert(Arc::new(bus))))
    }

    /// Whether a project has processes.
    fn runs(&self, project: &ProjectId) -> Result<bool, SupervisorError> {
        let pids = self.cgroups.pids(&names::unit_of(project));
        pids.map(|pids| !pids.is_empty()).map_err(|error| self.unreadable(error))
    }

    /// Whether nothing is left of a project that was stopped. The kernel says that it has no processes,
    /// and systemd must have seen the end too: only then does it take note of a failure.
    fn has_ended(&self, bus: &Bus, project: &ProjectId) -> Result<bool, SupervisorError> {
        let seen = bus.has_ended(&names::unit_of(project));
        Ok(seen.map_err(|refusal| explain(refusal, "stop", project))? && !self.runs(project)?)
    }

    /// Let Docker or Podman stop the containers of a project. They would go on when the program that started
    /// them is forced to end, and systemd does that too early.
    fn stop_containers(&self, project: &ProjectId) -> Result<(), SupervisorError> {
        let pids = self.cgroups.pids(&names::unit_of(project)).map_err(|error| self.unreadable(error))?;
        let clients = containers::clients(&pids);
        if !clients.is_empty() {
            // A sleeping program can't stop anything.
            let _ = self.wake(project);
            // Whoever can't be asked is stopped with the rest of the project.
            let _ = terminator::ask(&clients, CONTAINERS);
        }
        Ok(())
    }

    fn unreadable(&self, source: io::Error) -> SupervisorError {
        SupervisorError::File { path: self.cgroups.slice().to_owned(), source }
    }

    fn log_error(&self, project: &ProjectId) -> impl Fn(io::Error) -> SupervisorError {
        let path = self.logs.path(project);
        move |source| SupervisorError::File { path: path.clone(), source }
    }

    /// Wait until a project is awake or asleep.
    fn wait_for(
        &self,
        project: &ProjectId,
        wanted: Rest,
        action: &'static str,
    ) -> Result<(), SupervisorError> {
        let start = Instant::now();
        loop {
            match self.cgroups.rest(project).map_err(|error| self.unreadable(error))? {
                None => return Err(SupervisorError::NotRunning(project.clone())),
                Some(rest) if rest == wanted => return Ok(()),
                Some(_) if start.elapsed() >= MOMENT => {
                    return Err(SupervisorError::TimedOut {
                        action,
                        project: project.clone(),
                        waited: MOMENT,
                    });
                }
                Some(_) => thread::sleep(PAUSE),
            }
        }
    }

    /// Freeze a project and make sure that it worked.
    fn freeze(&self, bus: &Bus, project: &ProjectId) -> Result<(), SupervisorError> {
        let unit = names::unit_of(project);
        let asked = patiently(|| bus.freeze(&unit, || self.runs(project).unwrap_or(true)));
        asked.map_err(|refusal| explain(refusal, "freeze", project))?;
        self.wait_for(project, Rest::Asleep, "fall asleep")
    }

    fn is_watched(&self) -> Result<bool, SupervisorError> {
        self.attendance.is_watched().map_err(|error| SupervisorError::NoWatcher(error.to_string()))
    }

    /// Wait until nobody else puts a project to sleep and the watcher does not decide to end.
    fn turn(&self) -> Result<Turn, SupervisorError> {
        self.attendance.turn(TURN_LIMIT).map_err(|error| SupervisorError::NoWatcher(error.to_string()))
    }

    /// Make sure that a watcher runs. The caller has the turn, so the watcher can't end meanwhile.
    fn start_watcher(&self, bus: &Bus) -> Result<(), SupervisorError> {
        let Some(kennel) = self.kennel.to_str() else {
            return Err(SupervisorError::NoWatcher("the path of Kennel is not plain text".into()));
        };
        let start = Instant::now();
        while !self.is_watched()? {
            // One that is ending, or that starts again after a crash, still has the name.
            match bus.start(names::WATCHER, &unit::watcher(kennel)) {
                Ok(()) | Err(Refusal::Exists) => {}
                Err(refusal) => return Err(SupervisorError::NoWatcher(refusal.to_string())),
            }
            if start.elapsed() >= WATCHER_LIMIT {
                return Err(SupervisorError::NoWatcher("it does not answer".into()));
            }
            thread::sleep(PAUSE);
        }
        Ok(())
    }
}

impl Supervisor for SystemdSupervisor {
    fn start(&self, project: &Project) -> Result<(), SupervisorError> {
        let id = &project.id;
        if self.runs(id)? {
            return Err(SupervisorError::AlreadyRunning(id.clone()));
        }
        let dir = usable_folder(&project.dir)
            .map_err(|source| SupervisorError::File { path: project.dir.clone(), source })?;
        let bus = self.bus()?;
        self.logs.begin(id, &project.command).map_err(self.log_error(id))?;
        let shell = shell::usable(shell::of_user());
        let question = ShellQuestion::new(shell.clone(), &self.paths);
        let environment = question.ask(&dir, env::vars_os());
        if let Some(problem) = environment.problem {
            self.logs.note(id, &problem).map_err(self.log_error(id))?;
        }
        let refused =
            |message: String| SupervisorError::Refused { action: "start", project: id.clone(), message };
        let log = self.logs.path(id);
        let (Some(shell), Some(dir), Some(log)) = (shell.to_str(), dir.to_str(), log.to_str()) else {
            return Err(refused("the name of its folder is not plain text".into()));
        };
        let input = unit::endless_input().map_err(|error| refused(error.to_string()))?;
        let run = unit::Run { shell, dir, environment: &environment.variables, log, input: &input };
        let properties = unit::project(project, &run);
        let unit = names::unit_of(id);
        // A run that failed keeps its name until somebody has seen it.
        let _ = bus.reset(&unit);
        let start = Instant::now();
        loop {
            match bus.start(&unit, &properties) {
                Ok(()) => return Ok(()),
                // Newer versions need a moment to forget the last run.
                Err(Refusal::Exists) if self.runs(id)? => {
                    return Err(SupervisorError::AlreadyRunning(id.clone()));
                }
                Err(Refusal::Exists) if start.elapsed() < MOMENT => thread::sleep(PAUSE),
                Err(Refusal::Result(result)) => {
                    let end = reason(&bus, &unit);
                    if end.as_ref().is_ok_and(has_run) {
                        // A command with a typing mistake ends at once, and systemd may see the end
                        // before the start. It did start, and `failures` tells how it ended.
                        return Ok(());
                    }
                    let _ = bus.reset(&unit);
                    let why = match end {
                        Ok(ExitReason::Code(code)) => format!("{result}, code {code}"),
                        _ => result,
                    };
                    return Err(refused(format!("the command did not start ({why})")));
                }
                Err(refusal) => return Err(explain(refusal, "start", id)),
            }
        }
    }

    fn stop(&self, project: &ProjectId, how: Stop) -> Result<(), SupervisorError> {
        if !self.runs(project)? {
            return Err(SupervisorError::NotRunning(project.clone()));
        }
        let bus = self.bus()?;
        let unit = names::unit_of(project);
        if how == Stop::Gently {
            // A sleeping project can't tidy up, and newer versions of systemd refuse to stop one.
            let _ = self.wake(project);
        }
        self.stop_containers(project)?;
        let start = Instant::now();
        let (limit, asked) = match how {
            Stop::Gently => (GENTLY, bus.stop(&unit, GENTLY)),
            // Sleeping processes end too, there is no need to wake them.
            Stop::Now => (FORCED, bus.kill(&unit)),
        };
        match asked {
            // It may have ended by itself meanwhile.
            Ok(()) | Err(Refusal::NoUnit) => {}
            Err(refusal) => return Err(explain(refusal, "stop", project)),
        }
        while !self.has_ended(&bus, project)? {
            if start.elapsed() >= limit {
                return Err(SupervisorError::TimedOut {
                    action: "stop",
                    project: project.clone(),
                    waited: limit,
                });
            }
            thread::sleep(PAUSE);
        }
        // A forced project counts as failed, and many commands answer a request to end with a bad exit
        // code. That is no failure to tell.
        let _ = bus.reset(&unit);
        Ok(())
    }

    fn sleep(&self, project: &ProjectId) -> Result<(), SupervisorError> {
        if !self.runs(project)? {
            return Err(SupervisorError::NotRunning(project.clone()));
        }
        let bus = self.bus()?;
        let _turn = self.turn()?;
        self.start_watcher(&bus)?;
        let asleep = self.freeze(&bus, project).and_then(|()| self.is_watched()).and_then(|is_watched| {
            is_watched.then_some(()).ok_or_else(|| SupervisorError::NoWatcher("it ended at once".into()))
        });
        if asleep.is_err() {
            // Nothing may sleep unattended, whatever went wrong.
            let _ = self.wake(project);
        }
        asleep
    }

    fn wake(&self, project: &ProjectId) -> Result<(), SupervisorError> {
        match self.cgroups.rest(project).map_err(|error| self.unreadable(error))? {
            None => return Err(SupervisorError::NotRunning(project.clone())),
            Some(Rest::Awake) => return Ok(()),
            Some(Rest::Between | Rest::Asleep) => {}
        }
        let bus = self.bus()?;
        let unit = names::unit_of(project);
        let asked = patiently(|| bus.thaw(&unit, || self.runs(project).unwrap_or(true)));
        asked.map_err(|refusal| explain(refusal, "wake", project))?;
        self.wait_for(project, Rest::Awake, "wake up")
    }

    fn ensure_watcher(&self) -> Result<(), SupervisorError> {
        let bus = self.bus()?;
        let _turn = self.turn()?;
        self.start_watcher(&bus)
    }

    fn reclaim(&self, project: &ProjectId) -> Result<(), SupervisorError> {
        memory::give_back(&self.cgroups, project, memory::free_swap()).map_err(|error| self.unreadable(error))
    }

    fn units(&self) -> Result<Vec<Unit>, SupervisorError> {
        self.cgroups.units().map_err(|error| self.unreadable(error))
    }

    fn failures(&self) -> Result<Vec<Exit>, SupervisorError> {
        let bus = self.bus()?;
        let failed = bus.failed(names::PROJECTS).map_err(unavailable)?;
        let mut exits = Vec::new();
        for unit in failed {
            let Some(project) = names::project_of(&unit) else { continue };
            match reason(&bus, &unit) {
                Ok(reason) => exits.push(Exit { project, reason }),
                // Somebody started it again or removed it meanwhile.
                Err(Refusal::NoUnit) => {}
                Err(refusal) => return Err(unavailable(refusal)),
            }
        }
        Ok(exits)
    }

    fn log_tail(&self, project: &ProjectId, lines: usize) -> Result<Vec<String>, SupervisorError> {
        self.logs.tail(project, lines).map_err(self.log_error(project))
    }

    fn log_path(&self, project: &ProjectId) -> PathBuf {
        self.logs.path(project)
    }

    fn trim_log(&self, project: &ProjectId) -> Result<(), SupervisorError> {
        self.logs.trim(project).map_err(self.log_error(project))
    }

    fn spare(&self, project: &ProjectId, programs: &[ProcessKey]) -> Result<(), SupervisorError> {
        let is_there = |key: &&ProcessKey| Stat::read(key.pid).is_some_and(|stat| stat.key == **key);
        let pids: Vec<u32> = programs.iter().filter(is_there).map(|key| key.pid).collect();
        let Some(first) = pids.first() else { return Ok(()) };
        let moved = self.bus()?.start(&names::guests(*first), &unit::guests(&pids));
        moved.map_err(|refusal| explain(refusal, "spare the browser of", project))
    }

    fn forget(&self, project: &ProjectId) -> Result<(), SupervisorError> {
        // systemd may still know how the last run failed. Without systemd, there is nothing to forget.
        if let Ok(bus) = self.bus() {
            let _ = bus.reset(&names::unit_of(project));
        }
        self.logs.remove(project).map_err(self.log_error(project))
    }
}

/// Why a unit failed.
fn reason(bus: &Bus, unit: &str) -> Result<ExitReason, Refusal> {
    let result: String = bus.service(unit, "Result")?;
    let status: i32 = bus.service(unit, "ExecMainStatus")?;
    Ok(match result.as_str() {
        "exit-code" => ExitReason::Code(status),
        "signal" | "core-dump" => ExitReason::Signal(status),
        "oom-kill" => ExitReason::OutOfMemory,
        _ => ExitReason::Other(format!("systemd ended it ({result})")),
    })
}

/// Whether a run that ended this way had begun. systemd uses the codes from 200 on for what goes wrong
/// before the command, such as a folder that it can't enter.
fn has_run(end: &ExitReason) -> bool {
    match end {
        ExitReason::Code(code) => !(200..250).contains(code),
        ExitReason::Signal(_) | ExitReason::OutOfMemory => true,
        ExitReason::Other(_) => false,
    }
}

/// The folder as systemd takes it, if a program can run in it.
fn usable_folder(dir: &Path) -> io::Result<PathBuf> {
    if !fs::metadata(dir)?.is_dir() {
        return Err(io::ErrorKind::NotADirectory.into());
    }
    access(dir, Access::EXEC_OK)?;
    // Newer versions of systemd refuse a path that goes up. Going through the parts also drops doubled
    // slashes and single dots.
    let goes_up = dir.components().any(|part| part == Component::ParentDir);
    if goes_up { fs::canonicalize(dir) } else { Ok(dir.components().collect()) }
}

/// Ask again while systemd is busy with something else, such as the end of the last request.
fn patiently(ask: impl Fn() -> Result<(), Refusal>) -> Result<(), Refusal> {
    let start = Instant::now();
    loop {
        match ask() {
            Err(Refusal::Busy) if start.elapsed() < MOMENT => thread::sleep(PAUSE),
            answer => return answer,
        }
    }
}

/// Say what a refusal means for a project.
fn explain(refusal: Refusal, action: &'static str, project: &ProjectId) -> SupervisorError {
    let project = project.clone();
    match refusal {
        Refusal::NoUnit => SupervisorError::NotRunning(project),
        Refusal::Unreachable(error) => SupervisorError::Unavailable(Box::new(error)),
        Refusal::TimedOut(waited) => SupervisorError::TimedOut { action, project, waited },
        refusal => SupervisorError::Refused { action, project, message: refusal.to_string() },
    }
}

/// For questions that are not about one project.
fn unavailable(refusal: Refusal) -> SupervisorError {
    match refusal {
        Refusal::Unreachable(error) => SupervisorError::Unavailable(Box::new(error)),
        refusal => SupervisorError::Unavailable(refusal.to_string().into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_that_ended_at_once_did_run() {
        assert!(has_run(&ExitReason::Code(127)));
        assert!(has_run(&ExitReason::Signal(11)));
        assert!(!has_run(&ExitReason::Code(203)), "systemd could not run the shell");
        assert!(!has_run(&ExitReason::Other("systemd ended it (timeout)".into())));
    }
}
