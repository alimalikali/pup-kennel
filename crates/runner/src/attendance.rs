//! Makes sure that nothing sleeps while nobody is there to wake it.
//!
//! A sleeping project can't answer its visitors, so the watcher must run for as long as one sleeps. Two
//! files in the runtime folder take care of that. The watcher holds a lock on the first one while it
//! lives, and Linux lets go of it however the watcher ends. The second one belongs to whoever changes
//! what the watcher has to do: a project is put to sleep, or the watcher decides to end.

use std::{
    fs::{DirBuilder, File, OpenOptions, TryLockError},
    io,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

use kennel_core::paths::Paths;

/// How long a new watcher waits for its lock. Whoever asks whether a watcher runs holds the lock for a
/// moment, and must not be taken for one.
const PATIENCE: Duration = Duration::from_millis(500);

/// The two files.
#[derive(Clone, Debug)]
pub struct Attendance {
    folder: PathBuf,
}

/// While this exists, no watcher decides to end and nobody else puts a project to sleep.
#[derive(Debug)]
pub struct Turn {
    _turn: File,
}

impl Attendance {
    /// Use the runtime folder of this user.
    pub fn at(paths: &Paths) -> Self {
        Self { folder: paths.runtime.clone() }
    }

    /// Whether a watcher runs now.
    pub fn is_watched(&self) -> io::Result<bool> {
        match self.open("watcher")?.try_lock_shared() {
            Ok(()) => Ok(false),
            Err(TryLockError::WouldBlock) => Ok(true),
            Err(TryLockError::Error(error)) => Err(error),
        }
    }

    /// Wait for the turn to change something.
    pub fn turn(&self, limit: Duration) -> io::Result<Turn> {
        let turn = self.open("turn")?;
        if lock(&turn, limit)? { Ok(Turn { _turn: turn }) } else { Err(io::ErrorKind::TimedOut.into()) }
    }

    fn open(&self, name: &str) -> io::Result<File> {
        DirBuilder::new().recursive(true).mode(0o700).create(&self.folder)?;
        let path = self.folder.join(format!("{name}.lock"));
        OpenOptions::new().create(true).append(true).mode(0o600).open(path)
    }
}

/// Take a lock that somebody may hold for a while. `false` when the time is over.
fn lock(file: &File, limit: Duration) -> io::Result<bool> {
    let start = Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(true),
            Err(TryLockError::WouldBlock) if start.elapsed() >= limit => return Ok(false),
            Err(TryLockError::WouldBlock) => thread::sleep(Duration::from_millis(5)),
            Err(TryLockError::Error(error)) => return Err(error),
        }
    }
}

/// Says that this process is the watcher. `kennel watch` takes it first and keeps it until it ends.
///
/// Somebody may put a project to sleep in the moment in which the watcher finds nothing to do. So it
/// asks before it ends:
///
/// ```no_run
/// # use kennel_runner::WatcherLock;
/// # fn watch(paths: &kennel_core::paths::Paths, look_after_projects: impl Fn(),
/// #          nothing_to_do: impl Fn() -> bool) -> std::io::Result<()> {
/// let Some(mut lock) = WatcherLock::take(paths)? else {
///     return Ok(()); // Another watcher runs already.
/// };
/// loop {
///     look_after_projects(); // Returns when there has been nothing to do for a while.
///     if lock.try_exit(&nothing_to_do) {
///         return Ok(());
///     }
/// }
/// # }
/// ```
#[derive(Debug)]
pub struct WatcherLock {
    // Let go of in this order: who gets the turn next must find that nobody watches any more.
    _alive: File,
    turn: Option<Turn>,
    attendance: Attendance,
}

impl WatcherLock {
    /// Become the watcher. `None` when there is one already.
    pub fn take(paths: &Paths) -> io::Result<Option<Self>> {
        let attendance = Attendance::at(paths);
        let alive = attendance.open("watcher")?;
        Ok(lock(&alive, PATIENCE)?.then_some(Self { _alive: alive, turn: None, attendance }))
    }

    /// Whether the watcher may end now. `nothing_to_do` looks one last time whether a project sleeps or
    /// waits for automatic sleep, and nobody can put one to sleep meanwhile.
    ///
    /// After `true`, end the process. Until then, everybody who wants to put a project to sleep waits,
    /// and starts a new watcher afterwards.
    pub fn try_exit(&mut self, nothing_to_do: impl FnOnce() -> bool) -> bool {
        // When somebody else has the turn, there is something to do in a moment.
        self.turn = self.attendance.turn(Duration::ZERO).ok().filter(|_| nothing_to_do());
        self.turn.is_some()
    }
}

#[cfg(test)]
mod tests {
    use std::{os::unix::fs::PermissionsExt, thread, time::Instant};

    use super::*;

    const LONG: Duration = Duration::from_secs(20);

    fn desk() -> (tempfile::TempDir, Paths, Attendance) {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().to_owned();
        let paths = Paths::resolve(|name| Some(root.join(name))).unwrap();
        let attendance = Attendance::at(&paths);
        (folder, paths, attendance)
    }

    #[test]
    fn the_watcher_is_there_until_its_lock_is_gone() {
        let (_folder, paths, attendance) = desk();
        assert!(!attendance.is_watched().unwrap());
        let lock = WatcherLock::take(&paths).unwrap().unwrap();
        assert!(attendance.is_watched().unwrap());
        assert!(WatcherLock::take(&paths).unwrap().is_none(), "there may be only one");
        drop(lock);
        assert!(!attendance.is_watched().unwrap());
        assert!(WatcherLock::take(&paths).unwrap().is_some());
    }

    #[test]
    fn only_this_user_can_look_into_the_folder() {
        let (_folder, paths, _) = desk();
        let _lock = WatcherLock::take(&paths).unwrap();
        let mode = std::fs::metadata(&paths.runtime).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
    }

    #[test]
    fn many_questions_do_not_keep_a_watcher_from_starting() {
        let (_folder, paths, attendance) = desk();
        let started = std::sync::atomic::AtomicBool::new(false);
        thread::scope(|scope| {
            for _ in 0..3 {
                scope.spawn(|| {
                    while !started.load(std::sync::atomic::Ordering::Relaxed) {
                        attendance.is_watched().unwrap();
                    }
                });
            }
            let locks: Vec<bool> = (0..50).map(|_| WatcherLock::take(&paths).unwrap().is_some()).collect();
            started.store(true, std::sync::atomic::Ordering::Relaxed);
            assert_eq!(locks, [true; 50]);
        });
    }

    #[test]
    fn stays_when_there_is_something_to_do() {
        let (_folder, paths, attendance) = desk();
        let mut lock = WatcherLock::take(&paths).unwrap().unwrap();
        assert!(!lock.try_exit(|| false));
        // Others can go on.
        drop(attendance.turn(Duration::ZERO).unwrap());
        assert!(attendance.is_watched().unwrap());
    }

    #[test]
    fn stays_while_somebody_puts_a_project_to_sleep() {
        let (_folder, paths, attendance) = desk();
        let mut lock = WatcherLock::take(&paths).unwrap().unwrap();
        let turn = attendance.turn(LONG).unwrap();
        assert!(!lock.try_exit(|| true));
        drop(turn);
        assert!(lock.try_exit(|| true));
    }

    #[test]
    fn who_comes_while_the_watcher_ends_finds_no_watcher() {
        let (_folder, paths, attendance) = desk();
        let mut lock = WatcherLock::take(&paths).unwrap().unwrap();
        assert!(lock.try_exit(|| {
            assert!(attendance.turn(Duration::ZERO).is_err(), "nobody may change anything now");
            true
        }));
        thread::scope(|scope| {
            let sleeper = scope.spawn(|| {
                let _turn = attendance.turn(LONG).unwrap();
                attendance.is_watched().unwrap()
            });
            thread::sleep(Duration::from_millis(50));
            assert!(!sleeper.is_finished());
            drop(lock);
            assert!(!sleeper.join().unwrap());
        });
    }

    #[test]
    fn does_not_wait_for_ever() {
        let (_folder, _paths, attendance) = desk();
        let _turn = attendance.turn(LONG).unwrap();
        let start = Instant::now();
        let error = attendance.turn(Duration::from_millis(50)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!((Duration::from_millis(50)..LONG).contains(&start.elapsed()));
    }
}
