//! Only one window. Starting the app again brings the open window to the front.

use std::{
    fs::{self, DirBuilder, File, OpenOptions, Permissions, TryLockError},
    io::{self, ErrorKind, Read, Write},
    os::unix::{
        fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use kennel_core::paths::Paths;

/// What a second start says to the first window.
const SHOW: [u8; 5] = *b"show\n";

/// How long the first window may take to answer before it counts as stuck.
const PATIENCE: Duration = Duration::from_secs(2);

/// How often to try again while the first window is only just opening or closing.
const RETRY: Duration = Duration::from_millis(10);

/// Whether this start opens a window.
#[derive(Debug)]
pub enum Claim {
    /// It does. Keep the guard for as long as the window is there.
    First(Guard),
    /// There is a window already, and it heard that it should come to the front.
    Second,
}

/// Holds the place of the first window.
#[derive(Debug)]
pub struct Guard {
    socket: PathBuf,
    /// Linux gives the lock back when the program ends, however it ends.
    _lock: File,
}

impl Drop for Guard {
    fn drop(&mut self) {
        // The lock is still held here, so this can't be the socket of a newer window.
        let _ = fs::remove_file(&self.socket);
    }
}

/// Take the place of the only window, or ask the window that has it to show itself.
///
/// `on_show` runs on a thread of its own, once for every later start of the app.
///
/// An error means that the runtime folder can't be used, or that the first window is stuck. Open the
/// window anyway: two windows are better than none.
pub fn claim(paths: &Paths, on_show: impl Fn() + Send + 'static) -> io::Result<Claim> {
    DirBuilder::new().recursive(true).mode(0o700).create(&paths.runtime)?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(paths.runtime.join("window.lock"))?;
    let socket = paths.runtime.join("window.sock");
    let start = Instant::now();
    loop {
        match lock.try_lock() {
            Ok(()) => {
                listen(&socket, on_show)?;
                return Ok(Claim::First(Guard { socket, _lock: lock }));
            }
            Err(TryLockError::WouldBlock) => {}
            Err(TryLockError::Error(error)) => return Err(error),
        }
        match ask(&socket) {
            Ok(()) => return Ok(Claim::Second),
            Err(error) if start.elapsed() >= PATIENCE => return Err(error),
            Err(_) => thread::sleep(RETRY),
        }
    }
}

/// Ask the first window to show itself. Its answer matters, because Linux takes the question for a
/// window that is stuck, too.
fn ask(socket: &Path) -> io::Result<()> {
    let mut stream = UnixStream::connect(socket)?;
    stream.set_read_timeout(Some(PATIENCE))?;
    stream.write_all(&SHOW)?;
    stream.read_exact(&mut [0])
}

/// Wait for later starts. The caller holds the lock.
fn listen(socket: &Path, on_show: impl Fn() + Send + 'static) -> io::Result<()> {
    // A window that crashed leaves its socket behind.
    match fs::remove_file(socket) {
        Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let listener = UnixListener::bind(socket)?;
    fs::set_permissions(socket, Permissions::from_mode(0o600))?;
    let serve = move || {
        for stream in listener.incoming() {
            match stream {
                // Whoever says nothing, or something else, is not a later start of the app.
                Ok(stream) => drop(hear(stream, &on_show)),
                // Too many open files, for example. Without a pause this would keep a core busy.
                Err(_) => thread::sleep(Duration::from_secs(1)),
            }
        }
    };
    thread::Builder::new().name("instance".into()).spawn(serve)?;
    Ok(())
}

fn hear(mut stream: UnixStream, on_show: &impl Fn()) -> io::Result<()> {
    stream.set_read_timeout(Some(PATIENCE / 2))?;
    let mut question = [0; SHOW.len()];
    stream.read_exact(&mut question)?;
    if question == SHOW {
        on_show();
        stream.write_all(b"\n")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::{
        env,
        io::{BufRead, BufReader},
        process::{Child, ChildStderr, Command, Stdio},
    };

    use tempfile::TempDir;

    use super::*;

    const FOLDER: &str = "KENNEL_TEST_RUNTIME_DIR";

    fn paths(folder: &Path) -> Paths {
        Paths::resolve(|_| Some(folder.to_owned())).unwrap()
    }

    /// Not a test by itself: the other tests run this program again to get a second process.
    #[test]
    fn window_process() {
        let Some(folder) = env::var_os(FOLDER) else { return };
        match claim(&paths(Path::new(&folder)), || eprintln!("shown")) {
            Ok(Claim::First(_guard)) => {
                eprintln!("first");
                // Open until the test closes it.
                io::stdin().read_line(&mut String::new()).unwrap();
            }
            Ok(Claim::Second) => eprintln!("second"),
            Err(error) => eprintln!("error: {error}"),
        }
    }

    struct Window {
        process: Child,
        output: BufReader<ChildStderr>,
    }

    impl Window {
        fn open(folder: &TempDir) -> Self {
            let mut process = Command::new(env::current_exe().unwrap())
                .args(["--exact", "shell::instance::tests::window_process", "--nocapture"])
                .env(FOLDER, folder.path())
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            let output = BufReader::new(process.stderr.take().unwrap());
            Self { process, output }
        }

        fn says(&mut self) -> String {
            let mut line = String::new();
            self.output.read_line(&mut line).unwrap();
            line.trim_end().to_owned()
        }

        fn close(mut self) {
            drop(self.process.stdin.take());
            assert!(self.process.wait().unwrap().success());
        }

        fn crash(mut self) {
            self.process.kill().unwrap();
            self.process.wait().unwrap();
        }
    }

    fn socket(folder: &TempDir) -> PathBuf {
        folder.path().join("pup-kennel/window.sock")
    }

    #[test]
    fn a_second_start_shows_the_first_window_and_ends() {
        let folder = TempDir::new().unwrap();
        let mut first = Window::open(&folder);
        assert_eq!(first.says(), "first");
        for _ in 0..2 {
            let mut second = Window::open(&folder);
            assert_eq!(second.says(), "second");
            second.close();
            assert_eq!(first.says(), "shown");
        }
        first.close();
    }

    #[test]
    fn a_closed_window_leaves_nothing_in_the_way() {
        let folder = TempDir::new().unwrap();
        for _ in 0..2 {
            let mut window = Window::open(&folder);
            assert_eq!(window.says(), "first");
            window.close();
            assert!(!socket(&folder).exists());
        }
    }

    #[test]
    fn a_crashed_window_leaves_nothing_in_the_way() {
        let folder = TempDir::new().unwrap();
        let mut crashed = Window::open(&folder);
        assert_eq!(crashed.says(), "first");
        crashed.crash();
        assert!(socket(&folder).exists());

        let mut first = Window::open(&folder);
        assert_eq!(first.says(), "first");
        let mut second = Window::open(&folder);
        assert_eq!(second.says(), "second");
        assert_eq!(first.says(), "shown");
        first.close();
    }

    #[test]
    fn starts_at_the_same_moment_open_one_window() {
        let folder = TempDir::new().unwrap();
        let mut windows: Vec<_> = (0..6).map(|_| Window::open(&folder)).collect();
        let mut answers: Vec<_> = windows.iter_mut().map(Window::says).collect();
        // The first one may already hear about the others before it says so itself.
        answers.retain(|answer| answer != "second");
        assert_eq!(answers.len(), 1, "{answers:?}");
        windows.into_iter().for_each(Window::close);
    }

    /// Holds the place of the first window without listening.
    fn silent_window(folder: &TempDir) -> File {
        let runtime = paths(folder.path()).runtime;
        fs::create_dir(&runtime).unwrap();
        let lock = File::create(runtime.join("window.lock")).unwrap();
        lock.try_lock().unwrap();
        lock
    }

    #[test]
    fn a_window_that_is_just_closing_makes_room() {
        let folder = TempDir::new().unwrap();
        let closing = silent_window(&folder);
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(100));
            drop(closing);
        });
        assert!(matches!(claim(&paths(folder.path()), || {}), Ok(Claim::First(_))));
    }

    #[test]
    fn a_stuck_window_does_not_keep_others_from_opening() {
        let folder = TempDir::new().unwrap();
        let _stuck = silent_window(&folder);
        let _never_answers = UnixListener::bind(socket(&folder)).unwrap();
        assert!(claim(&paths(folder.path()), || {}).is_err());
    }

    #[test]
    fn strangers_do_not_show_the_window() {
        let folder = TempDir::new().unwrap();
        let mut first = Window::open(&folder);
        assert_eq!(first.says(), "first");
        drop(UnixStream::connect(socket(&folder)).unwrap());
        UnixStream::connect(socket(&folder)).unwrap().write_all(b"GET / HTTP/1.1\n").unwrap();
        let mut second = Window::open(&folder);
        assert_eq!(second.says(), "second");
        assert_eq!(first.says(), "shown");
        drop(first.process.stdin.take());
        assert_eq!(first.says(), "", "it was shown more than once");
    }

    #[test]
    fn only_the_user_can_reach_the_files() {
        let folder = TempDir::new().unwrap();
        let _window = claim(&paths(folder.path()), || {}).unwrap();
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        let runtime = paths(folder.path()).runtime;
        assert_eq!(mode(&runtime), 0o700);
        assert_eq!(mode(&runtime.join("window.sock")), 0o600);
        assert_eq!(mode(&runtime.join("window.lock")), 0o600);
    }

    #[test]
    fn an_unusable_folder_is_an_error() {
        let folder = TempDir::new().unwrap();
        fs::write(folder.path().join("pup-kennel"), "a file where the folder should be").unwrap();
        assert!(claim(&paths(folder.path()), || {}).is_err());
    }
}
