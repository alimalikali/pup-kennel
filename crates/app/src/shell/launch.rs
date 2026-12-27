//! Opens pages, folders and files in the apps that the person uses for them.
//!
//! Every function waits up to 2 seconds for the desktop to say that it can't.

use std::{
    ffi::OsString,
    io,
    path::{Path, absolute},
    process::{Command, ExitStatus, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

use kennel_core::{Port, words::one_line};

/// How long the desktop may take to say that it can't open something. Some apps run until their window
/// is closed, so there is no waiting for the end.
const SOON: Duration = Duration::from_secs(2);

/// What `setsid` answers when there is no such program.
const NO_PROGRAM: i32 = 127;

/// Why nothing opened, in words for the window.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum LaunchError {
    /// The folder or file does not exist.
    #[error("There is no {0} at {1}")]
    Missing(&'static str, String),
    /// `xdg-open` is not installed.
    #[error("Could not open {0}. Install the package xdg-utils and try again")]
    NoOpener(String),
    /// Linux starts no new programs, for example because the memory is full.
    #[error("Could not open {0}, because it could not be started: {1}")]
    NotStarted(String, String),
    /// The desktop knows no app for it, or the app ended with an error.
    #[error("Could not open {0}. Check in the system settings which app opens it")]
    Refused(String),
}

/// Open the page on this port in the browser.
pub fn open_page(port: Port) -> Result<(), LaunchError> {
    page(port).open(None)
}

/// Open a folder in the file manager.
pub fn open_folder(path: &Path) -> Result<(), LaunchError> {
    folder(path)?.open(None)
}

/// Open a file in the app for its type.
pub fn open_file(path: &Path) -> Result<(), LaunchError> {
    file(path)?.open(None)
}

struct Target {
    argument: OsString,
    /// How to call it in a message.
    name: String,
}

fn page(port: Port) -> Target {
    let name = format!("localhost:{}", port.get());
    Target { argument: format!("http://{name}").into(), name }
}

fn folder(path: &Path) -> Result<Target, LaunchError> {
    if path.is_dir() { Ok(place(path)) } else { Err(LaunchError::Missing("folder", shown(path))) }
}

fn file(path: &Path) -> Result<Target, LaunchError> {
    if path.is_file() { Ok(place(path)) } else { Err(LaunchError::Missing("file", shown(path))) }
}

fn place(path: &Path) -> Target {
    // `xdg-open` has no `--`, and takes a name such as `-x` for an option and `a:b` for an address. A
    // full path is always a path.
    let argument = absolute(path).unwrap_or_else(|_| path.to_owned()).into();
    Target { argument, name: shown(path) }
}

fn shown(path: &Path) -> String {
    one_line(&path.to_string_lossy())
}

impl Target {
    /// `programs` is where to look for `xdg-open` instead of `PATH`.
    fn open(self, programs: Option<&Path>) -> Result<(), LaunchError> {
        // In a session of its own, a browser survives the terminal that Kennel may run in.
        let mut command = Command::new("/usr/bin/setsid");
        command.arg("xdg-open").arg(self.argument);
        command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        if let Some(programs) = programs {
            command.env("PATH", programs);
        }
        match run(command) {
            Some(Ok(status)) if status.code() == Some(NO_PROGRAM) => Err(LaunchError::NoOpener(self.name)),
            Some(Ok(status)) if !status.success() => Err(LaunchError::Refused(self.name)),
            Some(Err(error)) => Err(LaunchError::NotStarted(self.name, error.to_string())),
            Some(Ok(_)) | None => Ok(()),
        }
    }
}

/// How the command ended, or `None` if it still runs after a while. The thread stays with it until it
/// ends, because Linux keeps an entry for every ended process that nobody waited for.
fn run(mut command: Command) -> Option<io::Result<ExitStatus>> {
    let (sender, receiver) = mpsc::channel();
    let wait = move || drop(sender.send(command.status()));
    match thread::Builder::new().name("opener".into()).spawn(wait) {
        Ok(_) => receiver.recv_timeout(SOON).ok(),
        Err(error) => Some(Err(error)),
    }
}

#[cfg(test)]
mod tests {
    use std::{ffi::OsStr, fs, os::unix::ffi::OsStrExt, time::Instant};

    use tempfile::TempDir;

    use super::*;

    /// A folder with a program that stands in for `xdg-open`.
    struct Desktop(TempDir);

    impl Desktop {
        /// `script` runs in this folder.
        fn with_opener(script: &str) -> Self {
            let folder = TempDir::new().unwrap();
            let program = folder.path().join("xdg-open");
            let script =
                format!("#!/bin/sh\nPATH=/usr/bin:/bin\ncd '{}'\n{script}\n", folder.path().display());
            // Written by another process, because Linux does not start a program that is still open for
            // writing, and a test that starts a process at this moment would keep it open.
            let write = "printf %s \"$2\" > \"$1\" && chmod 755 \"$1\"";
            let status = Command::new("sh").args(["-c", write, "sh"]).arg(program).arg(script).status();
            assert!(status.unwrap().success());
            Self(folder)
        }

        fn open(&self, target: Target) -> Result<(), LaunchError> {
            target.open(Some(self.0.path()))
        }

        fn wrote(&self, file: &str) -> Vec<u8> {
            fs::read(self.0.path().join(file)).unwrap()
        }

        fn wrote_text(&self, file: &str) -> String {
            String::from_utf8(self.wrote(file)).unwrap()
        }
    }

    fn port(number: u16) -> Port {
        Port::try_from(number).unwrap()
    }

    /// What `xdg-open` was asked for.
    const NOTE: &str = "printf '%s' \"$#\" > count; printf '%s' \"$1\" > asked";

    #[test]
    fn a_page_is_an_address() {
        let desktop = Desktop::with_opener(NOTE);
        desktop.open(page(port(3000))).unwrap();
        assert_eq!(desktop.wrote_text("count"), "1");
        assert_eq!(desktop.wrote_text("asked"), "http://localhost:3000");
    }

    #[test]
    fn unusual_names_arrive_unchanged() {
        let desktop = Desktop::with_opener(NOTE);
        let home = TempDir::new().unwrap();
        for name in ["my app", "$(touch x); 'y' \"z\"", "100%25", "میرا پروجیکٹ", "a:b", "*"] {
            let path = home.path().join(name);
            fs::create_dir(&path).unwrap();
            desktop.open(folder(&path).unwrap()).unwrap();
            assert_eq!(desktop.wrote("asked"), path.as_os_str().as_bytes());
        }
        let path = home.path().join(OsStr::from_bytes(b"not \xff UTF-8.log"));
        fs::write(&path, "").unwrap();
        desktop.open(file(&path).unwrap()).unwrap();
        assert_eq!(desktop.wrote("asked"), path.as_os_str().as_bytes());
    }

    #[test]
    fn a_name_is_never_an_option() {
        let desktop = Desktop::with_opener(NOTE);
        let here = tempfile::Builder::new().prefix("-").tempdir_in(".").unwrap();
        let name = Path::new(here.path().file_name().unwrap());
        assert!(name.to_str().unwrap().starts_with('-'));
        desktop.open(folder(name).unwrap()).unwrap();
        let asked = desktop.wrote_text("asked");
        assert!(asked.starts_with('/') && Path::new(&asked).ends_with(name), "{asked}");
    }

    #[test]
    fn the_app_gets_a_session_of_its_own_without_input_and_output() {
        let desktop = Desktop::with_opener(
            "echo $$ > pid; cut -d ' ' -f 6 /proc/$$/stat > session\n\
             for number in 0 1 2; do file=$(readlink /proc/$$/fd/$number); echo $file >> files; done",
        );
        desktop.open(page(port(3000))).unwrap();
        assert_eq!(desktop.wrote_text("session"), desktop.wrote_text("pid"));
        assert_eq!(desktop.wrote_text("files"), "/dev/null\n".repeat(3));
    }

    #[test]
    fn an_error_is_told() {
        let desktop = Desktop::with_opener("exit 3");
        let error = desktop.open(page(port(3000))).unwrap_err();
        assert_eq!(error, LaunchError::Refused("localhost:3000".into()));
        assert_eq!(
            error.to_string(),
            "Could not open localhost:3000. Check in the system settings which app opens it"
        );
    }

    #[test]
    fn a_missing_opener_is_told() {
        let empty = TempDir::new().unwrap();
        let error = page(port(3000)).open(Some(empty.path())).unwrap_err();
        assert_eq!(
            error.to_string(),
            "Could not open localhost:3000. Install the package xdg-utils and try again"
        );
    }

    #[test]
    fn a_missing_place_is_told_without_asking_the_desktop() {
        let error = open_folder(Path::new("/no/such\nfolder")).unwrap_err();
        assert_eq!(error.to_string(), "There is no folder at /no/such folder");
        let error = open_file(Path::new("/")).unwrap_err();
        assert_eq!(error.to_string(), "There is no file at /");
    }

    #[test]
    fn an_app_that_stays_is_no_error_and_leaves_nothing_behind() {
        let desktop = Desktop::with_opener("echo $$ > pid; sleep 3; exit 1");
        let start = Instant::now();
        desktop.open(page(port(3000))).unwrap();
        assert!(start.elapsed() < Duration::from_secs(3));

        let entry = Path::new("/proc").join(desktop.wrote_text("pid").trim());
        assert!(entry.exists());
        while entry.exists() {
            assert!(start.elapsed() < Duration::from_secs(20), "it is still in the list of processes");
            thread::sleep(Duration::from_millis(20));
        }
    }
}
