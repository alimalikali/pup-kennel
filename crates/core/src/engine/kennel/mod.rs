mod apps;
mod closing;
mod find;
mod outcome;
mod waiting;

use std::{
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

pub use self::outcome::{
    CloseError, Closed, FindError, QuitError, Ready, RemoveError, StartError, StartOptions, StopError,
};
use super::{
    LookError,
    eyes::{Eyes, Past},
};
use crate::{
    Draft, Overview, Project, ProjectId, ProjectState, Snapshot, Stray, Unit,
    rules::{guests, is_in_containers},
    store::{ProjectStore, StoreError},
    traits::{Clock, Probe, Stop, Supervisor, SupervisorError, Terminator},
};

/// Everything a person can do. The window and the `kennel` command both use it, so they behave the same.
///
/// It is safe to call from several threads. Waiting never blocks other calls.
pub struct Kennel {
    store: ProjectStore,
    supervisor: Arc<dyn Supervisor>,
    terminator: Arc<dyn Terminator>,
    eyes: Mutex<Eyes>,
    clock: Box<dyn Clock + Sync>,
    /// The number of this process.
    own_pid: u32,
}

impl Kennel {
    /// How long a process gets to end by itself before it is forced, as in pup-portman.
    pub const GRACE: Duration = Duration::from_secs(2);
    /// How long to wait for a port to become free after its holder ended.
    pub const PORT_RELEASE: Duration = Duration::from_secs(1);

    /// Put the parts together.
    pub fn new(
        store: ProjectStore,
        supervisor: Arc<dyn Supervisor>,
        terminator: Arc<dyn Terminator>,
        probe: Box<dyn Probe>,
        clock: Box<dyn Clock + Sync>,
        uid: u32,
        home: PathBuf,
    ) -> Self {
        let eyes = Mutex::new(Eyes::new(probe, uid, home));
        Self { store, supervisor, terminator, eyes, clock, own_pid: std::process::id() }
    }

    /// Pretend to be another process, one that the pretend Linux of a test knows.
    #[cfg(test)]
    pub(super) fn running_as(self, own_pid: u32) -> Self {
        Self { own_pid, ..self }
    }

    /// The saved projects.
    pub fn store(&self) -> &ProjectStore {
        &self.store
    }

    /// Find a saved project by what somebody typed: its id, its name in any case, or the beginning of
    /// either when only one project fits.
    pub fn find(&self, typed: &str) -> Result<Project, FindError> {
        find::find(&self.store.load()?.projects, typed)
    }

    /// Start a project. Returns once its command runs. Use [`Self::wait_until_ready`] to wait for its port.
    ///
    /// A project with automatic sleep also gets the watcher started.
    pub fn start(&self, id: &ProjectId, options: StartOptions) -> Result<(), StartError> {
        let view =
            self.look(|_, overview| overview.projects.into_iter().find(|view| view.project.id == *id))?;
        let view = view.ok_or_else(|| StoreError::Unknown(id.clone()))?;
        let project = view.project;
        match view.state {
            ProjectState::Off | ProjectState::Failed(_) => {}
            ProjectState::FolderMissing => return Err(StartError::FolderMissing(project.dir)),
            _ => return Err(StartError::AlreadyRunning(project.name)),
        }
        if let Some((port, holder)) = project.port.zip(view.port_taken_by) {
            if !options.take_port {
                return Err(StartError::PortTaken { port, holder });
            }
            match self.close_port(port, true) {
                // Its holder may have ended by itself meanwhile.
                Ok(_) | Err(CloseError::Free(_)) => {}
                Err(problem) => return Err(problem.into()),
            }
        }
        match self.supervisor.start(&project) {
            // Somebody else was faster.
            Err(SupervisorError::AlreadyRunning(_)) => return Err(StartError::AlreadyRunning(project.name)),
            started => started?,
        }
        self.watch(&project);
        Ok(())
    }

    /// Stop a project and all its helpers, also when it sleeps or was started outside Kennel.
    pub fn stop(&self, id: &ProjectId, how: Stop) -> Result<(), StopError> {
        if self.unit(id)?.is_some() {
            return Ok(self.stop_unit(id, how)?);
        }
        let processes = self.look(|snapshot, overview| {
            let own = |stray: &Stray| stray.saved_as.as_ref() == Some(id);
            let stray = overview.strays.into_iter().find(own)?;
            Some(self.spare_own_line(snapshot, stray.processes))
        })?;
        let processes = processes.ok_or_else(|| self.not_running(id))?;
        let grace = if how == Stop::Now { Duration::ZERO } else { Self::GRACE };
        Ok(self.terminator.terminate(&processes, grace)?)
    }

    /// Stop a project if it runs, and start it again.
    pub fn restart(&self, id: &ProjectId) -> Result<(), StartError> {
        let project = self.project(id)?;
        if !project.dir.is_dir() {
            // It could not start again, so it is better left running.
            return Err(StartError::FolderMissing(project.dir));
        }
        match self.stop(id, Stop::Gently) {
            Ok(()) => project.port.map_or(Ok(()), |port| self.wait_until_free(port))?,
            Err(StopError::NotRunning(_) | StopError::CantSleep { .. }) => {}
            Err(StopError::Terminate(problem)) => return Err(CloseError::from(problem).into()),
            Err(StopError::Supervisor(problem)) => return Err(problem.into()),
            Err(StopError::Probe(problem)) => return Err(problem.into()),
            Err(StopError::Store(problem)) => return Err(problem.into()),
        }
        self.start(id, StartOptions::default())
    }

    /// Put a running project to sleep.
    pub fn sleep(&self, id: &ProjectId) -> Result<(), StopError> {
        let project = self.project(id)?;
        let cant_sleep = |why| Err(StopError::CantSleep { name: project.name.clone(), why });
        let Some(unit) = self.unit(id)? else {
            return if self.runs_elsewhere(id)? {
                cant_sleep("Kennel did not start it. Restart it first")
            } else {
                Err(StopError::NotRunning(project.name))
            };
        };
        let (in_containers, guests) = self.probe(|probe| {
            (is_in_containers(&project, &unit, &probe.snapshot().listeners), guests(probe, &unit))
        })?;
        if in_containers {
            return cant_sleep("its containers run outside the project");
        }
        if !guests.is_empty() {
            self.supervisor.spare(id, &guests)?;
        }
        self.supervisor.sleep(id).map_err(|problem| self.or_not_running(id, problem))
    }

    /// Wake a sleeping project. Does nothing when it is awake.
    pub fn wake(&self, id: &ProjectId) -> Result<(), StopError> {
        if self.unit(id)?.is_none() {
            return if self.runs_elsewhere(id)? { Ok(()) } else { Err(self.not_running(id)) };
        }
        self.supervisor.wake(id).map_err(|problem| self.or_not_running(id, problem))
    }

    /// Remove a project from the list and forget what it printed. Refuses while Kennel runs it.
    pub fn remove(&self, id: &ProjectId) -> Result<Project, RemoveError> {
        if self.unit(id)?.is_some() {
            return Err(RemoveError::StillRunning(self.project(id)?.name));
        }
        let project = self.store.remove(id)?;
        // The project is gone from the list, also when its log stays behind.
        let _ = self.supervisor.forget(id);
        Ok(project)
    }

    /// Save a new project.
    pub fn add(&self, draft: Draft) -> Result<Project, StoreError> {
        self.store.add(draft)
    }

    /// Change a saved project. The change counts from its next start, only automatic sleep counts at once.
    pub fn update(&self, id: &ProjectId, draft: Draft) -> Result<Project, StoreError> {
        let project = self.store.update(id, draft)?;
        if self.unit(id).is_ok_and(|unit| unit.is_some()) {
            self.watch(&project);
        }
        Ok(project)
    }

    /// The last lines a project printed.
    pub fn log_tail(&self, id: &ProjectId, lines: usize) -> Result<Vec<String>, SupervisorError> {
        self.supervisor.log_tail(id, lines)
    }

    /// The file with everything a project printed.
    pub fn log_path(&self, id: &ProjectId) -> PathBuf {
        self.supervisor.log_path(id)
    }

    /// Make sure that somebody puts a project with automatic sleep to bed.
    fn watch(&self, project: &Project) {
        if project.auto_sleep_minutes.is_some() && project.can_sleep() {
            // Without the watcher the project stays awake, and it runs just as well.
            let _ = self.supervisor.ensure_watcher();
        }
    }

    /// Look at everything and read what a decision needs.
    ///
    /// Other calls wait while `read` runs, so it must not wait for anything itself.
    fn look<T>(&self, read: impl FnOnce(&Snapshot, Overview) -> T) -> Result<T, LookError> {
        let saved = self.store.load()?;
        let mut eyes = self.eyes.lock().unwrap_or_else(PoisonError::into_inner);
        eyes.refresh(self.clock.now())?;
        // Asked after the ports, so that no port of a project that just started looks like somebody else's.
        let units = self.supervisor.units()?;
        let overview = eyes.assemble(&saved, &units, &Past::default());
        Ok(read(eyes.probe.snapshot(), overview))
    }

    fn project(&self, id: &ProjectId) -> Result<Project, StoreError> {
        let mut projects = self.store.load()?.projects.into_iter();
        projects.find(|project| project.id == *id).ok_or_else(|| StoreError::Unknown(id.clone()))
    }

    /// The processes that Kennel runs for a project.
    fn unit(&self, id: &ProjectId) -> Result<Option<Unit>, SupervisorError> {
        Ok(self.supervisor.units()?.into_iter().find(|unit| unit.project == *id))
    }

    /// Whether a project runs without Kennel, for example in a terminal.
    fn runs_elsewhere(&self, id: &ProjectId) -> Result<bool, LookError> {
        self.look(|_, overview| overview.strays.iter().any(|stray| stray.saved_as.as_ref() == Some(id)))
    }

    /// Stop a project that Kennel runs. It may end by itself in the same moment, which is just as good.
    fn stop_unit(&self, id: &ProjectId, how: Stop) -> Result<(), SupervisorError> {
        if let Some(unit) = self.unit(id)?
            && let Ok(guests) = self.probe(|probe| guests(probe, &unit))
            && !guests.is_empty()
        {
            // When this fails, the browser ends with the project, because the project has to end.
            let _ = self.supervisor.spare(id, &guests);
        }
        match self.supervisor.stop(id, how) {
            Err(SupervisorError::NotRunning(_)) => Ok(()),
            stopped => stopped,
        }
    }

    fn not_running(&self, id: &ProjectId) -> StopError {
        self.project(id).map_or_else(StopError::from, |project| StopError::NotRunning(project.name))
    }

    /// Say it with the project's name when it ended in the same moment.
    fn or_not_running(&self, id: &ProjectId, problem: SupervisorError) -> StopError {
        match problem {
            SupervisorError::NotRunning(_) => self.not_running(id),
            problem => problem.into(),
        }
    }
}
