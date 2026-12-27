//! The real program, for everything that needs no systemd. `tests/e2e` tries the rest.

#![allow(clippy::unwrap_used, reason = "these are tests")]

use std::{
    fs,
    io::{BufRead, BufReader},
    net::TcpListener,
    path::PathBuf,
    process::{Child, Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

use tempfile::TempDir;

const KENNEL: &str = env!("CARGO_BIN_EXE_kennel");

/// A home folder of its own, in a session without systemd.
struct Desk(TempDir);

struct Answer {
    code: Option<i32>,
    out: String,
    err: String,
}

impl Desk {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        fs::create_dir_all(folder.path().join("home/shop")).unwrap();
        let package = r#"{"name": "shop", "scripts": {"dev": "next dev -p 3100"}}"#;
        fs::write(folder.path().join("home/shop/package.json"), package).unwrap();
        Self(folder)
    }

    fn home(&self) -> PathBuf {
        // Kennel saves folders as Linux knows them, and the temporary one may be behind a link.
        fs::canonicalize(self.0.path()).unwrap().join("home")
    }

    fn command(&self, program: &str) -> Command {
        let mut command = Command::new(program);
        command.env_clear().env("HOME", self.home()).env("PATH", "/usr/bin:/bin").env("SHELL", "/bin/sh");
        command.env("XDG_RUNTIME_DIR", self.0.path().join("run")).current_dir(self.home().join("shop"));
        command.stdin(Stdio::null());
        command
    }

    fn kennel(&self, arguments: &[&str]) -> Answer {
        self.command(KENNEL).args(arguments).output().unwrap().into()
    }

    /// A server that somebody started in the folder of the project, and its port.
    fn server(&self) -> (Child, String) {
        let listen = "import socket, time; s = socket.create_server(('127.0.0.1', 0)); \
                      print(s.getsockname()[1], flush=True); time.sleep(60)";
        let mut server = self.command("python3").args(["-c", listen]).stdout(Stdio::piped()).spawn().unwrap();
        let mut port = String::new();
        BufReader::new(server.stdout.take().unwrap()).read_line(&mut port).unwrap();
        (server, port.trim().to_owned())
    }
}

impl From<Output> for Answer {
    fn from(output: Output) -> Self {
        let text = |bytes| String::from_utf8(bytes).unwrap();
        Self { code: output.status.code(), out: text(output.stdout), err: text(output.stderr) }
    }
}

#[test]
fn saves_changes_and_removes_a_project() {
    let desk = Desk::new();
    let added = desk.kennel(&["add"]);
    assert_eq!((added.code, added.err.as_str()), (Some(0), ""));
    let saved = "Saved shop\n  Folder   ~/shop\n  Command  npm run dev\n  Port     3100\n";
    assert_eq!(added.out, format!("{saved}To start it, run: kennel start shop\n"));
    // Many folders give the same name, such as `frontend`.
    let again = desk.kennel(&["add"]);
    let said =
        "There is already a project called \"shop\". To save this one, give it another name with --name\n";
    assert_eq!((again.code, again.err.as_str()), (Some(2), said));

    let options = ["--name", "Shop API", "--port", "none", "--auto-sleep", "30"];
    let edited = desk.kennel(&[&["edit", "shop"], &options[..]].concat());
    assert_eq!(edited.code, Some(0), "{}", edited.err);
    assert!(
        edited.out.ends_with("  Port     none\n  Sleeps   after 30 min without visitors\n"),
        "{}",
        edited.out
    );
    let file = fs::read_to_string(desk.home().join(".config/pup-kennel/projects.toml")).unwrap();
    assert!(file.contains("name = \"Shop API\"") && file.contains("auto_sleep_minutes = 30"), "{file}");
    assert_eq!(desk.kennel(&["list"]).out, "Shop API  off  npm run dev\n");

    // The same command typed twice must not remove a project that begins with the same letters.
    let beginning = desk.kennel(&["remove", "sho"]);
    assert_eq!(beginning.code, Some(3));
    assert_eq!(beginning.err, "There is no project called \"sho\". Did you mean \"Shop API\"?\n");
    let removed = desk.kennel(&["remove", "shop api"]);
    assert_eq!(removed.out, "Removed Shop API. Its folder ~/shop was not touched\n");
    assert!(desk.home().join("shop/package.json").exists());
}

#[test]
fn says_what_was_wrong_with_the_arguments() {
    let desk = Desk::new();
    fs::create_dir(desk.home().join("empty")).unwrap();
    for (arguments, code, part) in [
        (
            &["start", "nobody"] as &[&str],
            3,
            "There is no project called \"nobody\". To see your projects, run",
        ),
        (&["edit", "nobody", "--port", "0"], 2, "use a number from 1 to 65535, or none"),
        (&["add", "../nowhere"], 2, "There is no folder at ../nowhere"),
        (&["add", "../empty"], 2, "Add the command that starts the project, such as npm run dev"),
        (&["add", "--command", "npm start &"], 2, "Leave out the & at the end"),
        (&["stop", "70000"], 2, "A port is a number between 1 and 65535"),
        (&["import"], 1, "There are no names from pup-portman at ~/.config/pup-portman/projects.json or ~/"),
        (&["wake"], 2, "required"),
        (&["leftovers", "--stop", "--json"], 2, "cannot be used with"),
    ] {
        let answer = desk.kennel(arguments);
        assert_eq!((answer.code, answer.out.as_str()), (Some(code), ""), "{arguments:?}: {}", answer.err);
        assert!(answer.err.contains(part), "{arguments:?}: {}", answer.err);
    }
}

#[test]
fn never_stops_what_it_runs_in() {
    let desk = Desk::new();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port().to_string();
    let asks = desk.kennel(&["stop", &port]);
    assert_eq!(asks.code, Some(6), "{}", asks.err);
    assert!(
        asks.err.ends_with(&format!("To stop it anyway, run: kennel stop {port} --yes\n")),
        "{}",
        asks.err
    );
    let sure = desk.kennel(&["stop", &port, "--yes"]);
    assert_eq!(sure.code, Some(1), "{}", sure.err);
    assert!(sure.err.ends_with("which this command runs in\n"), "{}", sure.err);

    drop(listener);
    let free = desk.kennel(&["stop", &format!(":{port}")]);
    assert_eq!((free.code, free.err), (Some(3), format!("Nothing is using port {port}\n")));
}

#[test]
fn closes_the_port_of_a_dev_server_also_when_the_home_folder_is_a_link() {
    let desk = Desk::new();
    let link = desk.0.path().join("link");
    std::os::unix::fs::symlink(desk.home(), &link).unwrap();
    let (mut server, port) = desk.server();
    let stopped =
        Answer::from(desk.command(KENNEL).env("HOME", &link).args(["stop", &port]).output().unwrap());
    let said = format!("Stopped shop. Port {port} is free\n");
    assert_eq!((stopped.code, stopped.out, stopped.err), (Some(0), said, String::new()));
    assert!(!server.wait().unwrap().success());
}

#[test]
fn says_where_the_output_of_a_project_is_that_somebody_else_started() {
    let desk = Desk::new();
    desk.kennel(&["add"]);
    let never_ran = desk.kennel(&["logs", "shop"]);
    assert_eq!((never_ran.code, never_ran.err.as_str()), (Some(0), "shop has not printed anything yet\n"));
    let not_asked = desk.kennel(&["logs", "shop", "-n", "0"]);
    assert_eq!((not_asked.code, not_asked.err.as_str()), (Some(0), ""));

    let (mut server, port) = desk.server();
    desk.kennel(&["edit", "shop", "--port", &port]);
    let elsewhere = desk.kennel(&["logs", "shop"]);
    server.kill().unwrap();
    server.wait().unwrap();
    let said = "Kennel did not start shop, so what it prints now is where it was started\n";
    assert_eq!((elsewhere.code, elsewhere.out.as_str(), elsewhere.err.as_str()), (Some(0), "", said));
}

#[test]
fn a_mistake_in_the_saved_projects_hides_nothing_else() {
    let desk = Desk::new();
    desk.kennel(&["add"]);
    let file = desk.home().join(".config/pup-kennel/projects.toml");
    fs::write(&file, fs::read_to_string(&file).unwrap().replace("port = 3100", "port = 3100,")).unwrap();
    for (arguments, part) in [
        (&["ports"] as &[&str], ""),
        (&["ports", "--json"], "\"ports\": ["),
        (&["status"], "\nMemory "),
        (&["leftovers"], "Nothing was left running."),
    ] {
        let answer = desk.kennel(arguments);
        assert!(!answer.out.is_empty() && answer.out.contains(part), "{arguments:?}: {}", answer.out);
        assert_eq!(answer.code, Some(1), "{arguments:?}");
        assert!(answer.err.contains("projects.toml has a mistake in it"), "{arguments:?}: {}", answer.err);
    }
    // These need to know the projects.
    for arguments in [&[] as &[&str], &["list"], &["leftovers", "--stop"], &["stop", "1"]] {
        let answer = desk.kennel(arguments);
        assert_eq!((answer.code, answer.out.as_str()), (Some(1), ""), "{arguments:?}: {}", answer.err);
    }
}

#[test]
fn works_without_systemd_as_far_as_that_goes() {
    let desk = Desk::new();
    assert_eq!(desk.kennel(&["wake", "--all"]).out, "Nothing sleeps.\n");
    desk.kennel(&["add"]);
    let start = desk.kennel(&["start", "shop"]);
    // A stop that needs systemd says the same.
    let said = "systemd is not running for this user, so Kennel can't start or stop projects. \
                Run `kennel doctor` for details\n";
    assert_eq!((start.code, start.err.as_str()), (Some(5), said));
    let doctor = desk.kennel(&["doctor"]);
    assert_eq!(
        (doctor.code, doctor.err.as_str()),
        (Some(5), "This laptop lacks something that Kennel needs\n")
    );
    assert!(doctor.out.contains("\nmissing   systemd "), "{}", doctor.out);
    assert!(doctor.out.contains("~/.config/pup-kennel/projects.toml"), "{}", doctor.out);
    let home = desk.home().display().to_string();
    assert!(!doctor.out.contains(&home) && !doctor.out.contains("npm"), "{}", doctor.out);
}

#[test]
fn opens_the_window_that_came_with_it() {
    let desk = Desk::new();
    let folder = desk.home().join("bin");
    // Other processes write the programs, because Linux starts none that is still open for writing.
    let shell = |script: &str| {
        let status = desk.command("sh").args(["-c", script, KENNEL]).arg(&folder).status();
        assert!(status.unwrap().success());
    };
    shell("mkdir \"$1\" && cp \"$0\" \"$1/kennel\"");
    let window = || {
        Answer::from(desk.command(folder.join("kennel").to_str().unwrap()).arg("window").output().unwrap())
    };
    let missing = window();
    assert_eq!(missing.code, Some(1));
    assert_eq!(missing.err, "The window is not installed: there is no program pup-kennel\n");

    shell("cd \"$1\" && echo '#!/bin/sh\ntouch ~/opened' > pup-kennel && chmod +x pup-kennel");
    let opened = window();
    assert_eq!((opened.code, opened.err.as_str()), (Some(0), ""));
    assert!(desk.home().join("opened").exists());

    shell("cd \"$1\" && echo '#!/bin/sh\nexit 1' > pup-kennel");
    let broken = window();
    assert_eq!(broken.code, Some(1));
    assert_eq!(broken.err, "The window did not open. It needs a desktop, and this terminal has none\n");
}

#[test]
fn completions_need_no_session() {
    for shell in ["bash", "zsh", "fish"] {
        let output = Command::new(KENNEL).args(["completions", shell]).env_clear().output().unwrap();
        let script = String::from_utf8(output.stdout).unwrap();
        assert!(output.status.success() && script.contains("leftovers"), "{shell}");
        assert!(!script.contains("watch"), "{shell} offers a command that the help leaves out");
    }
}

#[test]
fn stops_following_a_project_when_nobody_reads_any_more() {
    let desk = Desk::new();
    desk.kennel(&["add"]);
    let mut command = desk.command(KENNEL);
    let mut following = command.args(["logs", "shop", "--follow"]).stdout(Stdio::piped()).spawn().unwrap();
    drop(following.stdout.take());
    let end = Instant::now() + Duration::from_secs(10);
    while following.try_wait().unwrap().is_none() && Instant::now() < end {
        thread::sleep(Duration::from_millis(20));
    }
    let _ = following.kill();
    assert!(following.wait().unwrap().success(), "it waited for the project to print something");
}

#[test]
fn a_reader_may_stop_early_but_a_full_disk_is_a_failure() {
    let desk = Desk::new();
    let script = "{ \"$0\" status; echo \"code $?\" >&2; } | true";
    let output = desk.command("sh").args(["-c", script, KENNEL]).output().unwrap();
    assert_eq!(String::from_utf8(output.stderr).unwrap(), "code 0\n");
    let full = desk.command("sh").args(["-c", "\"$0\" list > /dev/full", KENNEL]).output().unwrap();
    assert_eq!(full.status.code(), Some(1));
    assert!(String::from_utf8(full.stderr).unwrap().starts_with("Could not write the answer: No space"));
}
