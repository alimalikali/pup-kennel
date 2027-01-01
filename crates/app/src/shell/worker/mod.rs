//! The worker behind the window. It looks at the laptop and does what people ask for, so the window never
//! waits for anything.

mod desktop;
mod looker;
mod outcome;
#[cfg(test)]
mod tests;
mod warner;

use std::{
    collections::VecDeque,
    convert::Infallible,
    env,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
};

use kennel_core::{
    Stray,
    autostart::Autostart,
    detect,
    engine::{Kennel, Monitor},
    traits::Stop,
};

use self::{
    desktop::{Desktop, RealDesktop},
    looker::{Looker, News},
};
use super::launch::LaunchError;
use crate::{
    messages::{Event, Outcome, Request, Task},
    window::Emit,
};

/// What people asked for and is not done yet.
pub struct Unfinished(Receiver<Infallible>);

impl Unfinished {
    /// Wait until everything is done, once the sender for requests is dropped. Somebody may close the window
    /// right after a click, and half a restart is a project that stopped.
    pub fn wait(self) {
        // Nobody ever sends anything. This ends when the last thread with work let go of its sender.
        let _ = self.0.recv();
    }
}

/// Holds up [`Unfinished::wait`] for as long as it lives.
type Work = Sender<Infallible>;

/// Start the worker. `home` is written as `~` in what it says.
///
/// It ends when the sender is dropped. How a project comes up is up to systemd then.
pub fn spawn(
    kennel: Arc<Kennel>,
    monitor: Monitor,
    home: PathBuf,
    emit: Emit,
) -> (Sender<Request>, Unfinished) {
    let autostart = Autostart::resolve(&home, |name| env::var(name).ok());
    start(kennel, monitor, home, emit, Arc::new(RealDesktop(autostart)))
}

fn start(
    kennel: Arc<Kennel>,
    monitor: Monitor,
    home: PathBuf,
    emit: Emit,
    desktop: Arc<dyn Desktop>,
) -> (Sender<Request>, Unfinished) {
    let (requests, inbox) = mpsc::channel();
    let (work, unfinished) = mpsc::channel();
    let (news, for_looker) = mpsc::channel();
    let strays = Arc::default();
    let looker = Looker::new(
        Arc::clone(&kennel),
        monitor,
        home.clone(),
        Arc::clone(&strays),
        Arc::clone(&emit),
        Arc::clone(&desktop),
    );
    let worker = Arc::new(Worker {
        kennel,
        home,
        desktop,
        emit,
        news,
        strays,
        lines: Mutex::default(),
        is_picking: AtomicBool::new(false),
    });
    // The looker also saves the settings.
    let looking = work.clone();
    worker.aside(move |_| {
        looker.run(&for_looker);
        drop(looking);
    });
    let serving = Arc::clone(&worker);
    worker.aside(move |_| serving.serve(&inbox, &work));
    (requests, Unfinished(unfinished))
}

struct Worker {
    kennel: Arc<Kennel>,
    home: PathBuf,
    desktop: Arc<dyn Desktop>,
    emit: Emit,
    news: Sender<News>,
    /// The dev servers outside Kennel at the last look.
    strays: Arc<Mutex<Vec<Stray>>>,
    /// Tasks that wait for each other stand in one line. The first one of each line is being done.
    lines: Mutex<Vec<VecDeque<Task>>>,
    /// The folder dialog is open.
    is_picking: AtomicBool,
}

impl Worker {
    fn serve(self: &Arc<Self>, inbox: &Receiver<Request>, work: &Work) {
        for request in inbox {
            match request {
                Request::Pace(pace) => self.tell(News::Pace(pace)),
                Request::FollowLog(id) => self.tell(News::Follow(id)),
                Request::SetSettings(settings) => self.tell(News::SetSettings(settings)),
                Request::ListStartup => self.aside(Self::list_startup),
                Request::Do(task) => self.line_up(task, work.clone()),
                Request::Suggest(dir) => self.aside(move |worker| {
                    let suggestion = detect::suggest(&dir);
                    (worker.emit)(Event::Suggested(dir, suggestion));
                }),
                Request::PickFolder(window) => self.aside(move |worker| worker.pick_folder(&window)),
                Request::OpenPage(port) => {
                    self.aside(move |worker| worker.opened(&worker.desktop.open_page(port)));
                }
                Request::OpenFolder(path) => {
                    self.aside(move |worker| worker.opened(&worker.desktop.open_folder(&path)));
                }
                Request::OpenLog(id) => self.aside(move |worker| {
                    worker.opened(&worker.desktop.open_file(&worker.kennel.log_path(&id)));
                }),
            }
        }
        self.tell(News::End);
    }

    /// Do something on a thread of its own.
    fn aside(self: &Arc<Self>, work: impl FnOnce(&Self) + Send + 'static) {
        let worker = Arc::clone(self);
        if let Err(problem) = on_a_thread(move || work(&worker)) {
            (self.emit)(Event::Problem(problem));
        }
    }

    fn tell(&self, news: News) {
        // Nobody listens any more when the window is closed.
        let _ = self.news.send(news);
    }

    fn pick_folder(&self, window: &str) {
        // A second click does not open a second dialog.
        if self.is_picking.swap(true, Ordering::Relaxed) {
            return;
        }
        let event = self.desktop.pick_folder(window).map_or(Event::NoFolderDialog, Event::Picked);
        self.is_picking.store(false, Ordering::Relaxed);
        (self.emit)(event);
    }

    fn list_startup(&self) {
        (self.emit)(Event::Startup(self.desktop.startup()));
    }

    fn opened(&self, result: &Result<(), LaunchError>) {
        if let Err(problem) = result {
            (self.emit)(Event::Problem(shorten(&problem.to_string(), &self.home)));
        }
    }

    /// Start a task, or put it behind the tasks that it has to wait for. A task that is there already is
    /// not done twice.
    fn line_up(self: &Arc<Self>, task: Task, work: Work) {
        let mut lines = lock(&self.lines);
        let line = lines.iter_mut().find(|line| line.front().is_some_and(|first| excludes(first, &task)));
        if let Some(line) = line {
            if !line.contains(&task) {
                line.push_back(task);
            }
            return;
        }
        lines.push(VecDeque::from([task.clone()]));
        drop(lines);
        let (worker, first) = (Arc::clone(self), task.clone());
        let work_off = move || {
            worker.work_off(first);
            drop(work);
        };
        if let Err(message) = on_a_thread(work_off) {
            self.next_after(&task);
            self.end(task, Outcome::Failed { message, last_lines: Vec::new(), offer: None });
        }
    }

    /// Do a task, and then the ones that were asked for meanwhile.
    fn work_off(self: &Arc<Self>, first: Task) {
        let mut next = Some(first);
        while let Some(task) = next {
            (self.emit)(Event::Began(task.clone()));
            let strays = lock(&self.strays).clone();
            let outcome = if let Task::SwitchStartup { id, is_on } = &task {
                let switched = self.desktop.switch_startup(id, *is_on);
                // Also when nothing was saved, so that the switch goes back.
                self.list_startup();
                Some(outcome::quietly(switched))
            } else {
                outcome::of(&self.kennel, &strays, &task)
            };
            // Out of the line before its end is told, so that it can be asked for again right after.
            next = self.next_after(&task);
            match outcome {
                Some(outcome) => self.end(task, outcome),
                None => self.wait_for_start(task),
            }
        }
    }

    /// Wait until a project is there, beside its line. The next task may be the one that stops it.
    fn wait_for_start(self: &Arc<Self>, task: Task) {
        let (worker, start) = (Arc::clone(self), task.clone());
        let wait = move || {
            if let Some(id) = start.project() {
                let outcome = outcome::of_start(&worker.kennel, id);
                worker.end(start, outcome);
            }
        };
        if on_a_thread(wait).is_err() {
            // It runs, and the next looks show how it goes on.
            self.end(task, Outcome::Done(None));
        }
    }

    /// Tell how a task ended.
    fn end(&self, task: Task, mut outcome: Outcome) {
        if let Outcome::Failed { message, .. } = &mut outcome {
            *message = shorten(message, &self.home);
        }
        self.tell(News::Ended(Box::new(Event::Ended(task, outcome))));
    }

    /// Take a task that ended out of its line. Returns the one behind it.
    fn next_after(&self, task: &Task) -> Option<Task> {
        let mut lines = lock(&self.lines);
        let place = lines.iter().position(|line| line.front() == Some(task))?;
        let line = lines.get_mut(place)?;
        line.pop_front();
        let next = line.front().cloned();
        if next.is_none() {
            lines.swap_remove(place);
        }
        next
    }
}

/// Write the home folder as `~`, as everywhere in the window.
fn shorten(text: &str, home: &Path) -> String {
    text.replace(&format!("{}/", home.display()), "~/")
}

fn on_a_thread(work: impl FnOnce() + Send + 'static) -> Result<(), String> {
    let thread = thread::Builder::new().name("worker".into()).spawn(work);
    thread.map(drop).map_err(|error| format!("Your laptop can't start this now: {error}"))
}

/// Whether a task has to wait for the one before it, because they are about the same project, or are the same.
fn excludes(first: &Task, next: &Task) -> bool {
    match (first, next) {
        // A project that doesn't want to stop is the reason for force.
        (Task::Stop { how: Stop::Gently, .. }, Task::Stop { how: Stop::Now, .. }) => false,
        _ => match (first.project(), next.project()) {
            (Some(first), Some(next)) => first == next,
            _ => first == next,
        },
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
