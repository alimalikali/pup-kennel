use std::{
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::{ffi::OsStrExt, fs::PermissionsExt, fs::symlink},
    path::Path,
    process::{Command, Stdio},
    thread,
};

use tempfile::TempDir;

use super::*;
use crate::testing::port;

/// A config folder of its own, and two folders that projects can live in.
struct Laptop {
    root: TempDir,
}

impl Laptop {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        for name in ["ledgerly", "payroll"] {
            fs::create_dir(root.path().join(name)).unwrap();
        }
        Self { root }
    }

    fn file(&self) -> PathBuf {
        self.root.path().join("config/pup-kennel/projects.toml")
    }

    fn store(&self) -> ProjectStore {
        ProjectStore::new(self.file())
    }

    fn dir(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
    }

    fn draft(&self, name: &str) -> Draft {
        Draft {
            name: name.into(),
            dir: self.dir("ledgerly"),
            command: "npm run dev".into(),
            ..Draft::default()
        }
    }

    fn write(&self, text: impl AsRef<[u8]>) {
        fs::create_dir_all(self.file().parent().unwrap()).unwrap();
        fs::write(self.file(), text).unwrap();
    }

    fn text(&self) -> String {
        fs::read_to_string(self.file()).unwrap()
    }
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

fn problem(result: Result<Project, StoreError>) -> DraftProblem {
    match result {
        Err(StoreError::Draft(problem)) => problem,
        other => panic!("not a problem with the draft: {other:?}"),
    }
}

const ONE_PROJECT: &str = "version = 1

[[project]]
id = \"web\"
name = \"Web\"
dir = \"/srv/web\"
command = \"npm run dev\"
";

#[test]
fn a_missing_or_empty_file_means_nothing_is_saved() {
    let laptop = Laptop::new();
    assert_eq!(laptop.store().load().unwrap(), Saved::default());
    for text in ["", "\n\n", "# nothing yet\n", "version = 1\n"] {
        laptop.write(text);
        assert_eq!(laptop.store().load().unwrap(), Saved::default(), "{text:?}");
    }
}

#[test]
fn every_field_survives_saving() {
    let laptop = Laptop::new();
    let store = laptop.store();
    let full = Draft {
        port: Some(port(3000)),
        auto_sleep_minutes: 30.try_into().ok(),
        command: r#"PORT=3000 node -e "console.log('a\\b')" # کام"#.into(),
        ..laptop.draft("Ledgerly کام")
    };
    let first = store.add(full.clone()).unwrap();
    let second = store.add(laptop.draft("Payroll")).unwrap();
    store.set_settings(Settings { tray_icon: true, ..Settings::default() }).unwrap();
    store.add_port_names(&BTreeMap::from([(port(5432), "database".into())])).unwrap();

    let saved = laptop.store().load().unwrap();
    assert_eq!(saved.projects, [first.clone(), second]);
    assert_eq!(Draft::from(first), full);
    assert_eq!(saved.settings, Settings { tray_icon: true, ..Settings::default() });
    assert_eq!(saved.port_names, BTreeMap::from([(port(5432), "database".into())]));
}

#[test]
fn the_file_reads_like_the_one_in_the_design() {
    let laptop = Laptop::new();
    let draft =
        Draft { port: Some(port(3000)), auto_sleep_minutes: 30.try_into().ok(), ..laptop.draft("Ledgerly") };
    laptop.store().add(draft).unwrap();
    laptop.store().add_port_names(&BTreeMap::from([(port(5432), "database".into())])).unwrap();
    let text = laptop.text();
    let (comment, rest) = text.split_once('\n').unwrap();
    assert!(
        comment.starts_with("# ") && comment.contains("edit") && comment.contains("comments"),
        "{comment}"
    );
    let expected = format!(
        "version = 1

[[project]]
id = \"ledgerly\"
name = \"Ledgerly\"
dir = \"{}\"
command = \"npm run dev\"
port = 3000
auto_sleep_minutes = 30

[port_names]
5432 = \"database\"

[settings]
tray_icon = false
warnings = true
",
        laptop.dir("ledgerly").display()
    );
    assert_eq!(rest.trim_start(), expected);
}

#[test]
fn a_second_project_with_the_same_id_gets_a_number() {
    let laptop = Laptop::new();
    let ids =
        ["Web App", "Web-App!", "web.app"].map(|name| laptop.store().add(laptop.draft(name)).unwrap().id);
    assert_eq!(ids.each_ref().map(ProjectId::as_str), ["web-app", "web-app-2", "web-app-3"]);
}

#[test]
fn drafts_are_tidied_up() {
    let laptop = Laptop::new();
    let mut folder = laptop.dir("ledgerly").into_os_string();
    folder.push("/./");
    let draft = Draft {
        name: "  Ledgerly\tWeb ".into(),
        dir: folder.into(),
        command: " npm run dev \n".into(),
        ..Draft::default()
    };
    let project = laptop.store().add(draft).unwrap();
    assert_eq!((project.name.as_str(), project.command.as_str()), ("Ledgerly Web", "npm run dev"));
    assert_eq!(project.dir.as_os_str(), laptop.dir("ledgerly").as_os_str());

    let home = Draft { dir: "~".into(), ..laptop.draft("Home") };
    assert_eq!(laptop.store().add(home).unwrap().dir, std::env::home_dir().unwrap());
}

#[test]
fn a_name_must_be_there_short_and_free() {
    let laptop = Laptop::new();
    let add = |name: &str| laptop.store().add(laptop.draft(name));
    add("Ledgerly").unwrap();
    add(&"x".repeat(Draft::MAX_NAME)).unwrap();
    assert_eq!(problem(add(" \u{1b} ")), DraftProblem::NoName);
    assert_eq!(problem(add(&"é".repeat(Draft::MAX_NAME + 1))), DraftProblem::LongName);
    assert_eq!(problem(add("LEDGERLY ")), DraftProblem::NameTaken("Ledgerly".into()));
}

#[test]
fn a_command_must_be_one_line_and_stay_in_front() {
    let laptop = Laptop::new();
    let add = |command: &str| {
        laptop.store().add(Draft { command: command.into(), ..laptop.draft(&format!("run {command}")) })
    };
    assert_eq!(problem(add("  ")), DraftProblem::NoCommand);
    for command in ["npm run dev\nrm -rf x", "npm run dev\u{1b}[2J", "a\0b"] {
        let draft = Draft { command: command.into(), ..laptop.draft("Broken") };
        assert_eq!(problem(laptop.store().add(draft)), DraftProblem::BrokenCommand, "{command:?}");
    }
    for command in ["npm run dev &", "npm run dev&", "npm run api & npm run web &"] {
        assert_eq!(problem(add(command)), DraftProblem::Background, "{command}");
    }
    for command in ["npm run api & npm run web", "npm run build &&", "node a.js -d"] {
        add(command).unwrap_or_else(|error| panic!("{command}: {error}"));
    }
}

#[test]
fn containers_must_stay_in_front() {
    let laptop = Laptop::new();
    let add = |command: &str| {
        laptop.store().add(Draft { command: command.into(), ..laptop.draft(&format!("run {command}")) })
    };
    for (command, option) in [
        ("docker compose up -d", "-d"),
        ("docker compose -f dev.yml up --build web --detach", "--detach"),
        ("docker-compose up -d", "-d"),
        ("cd api && podman compose up -d", "-d"),
        ("npm run build; docker compose up -d;", "-d"),
        ("docker run --rm -d nginx", "-d"),
        ("docker run -p 8080:80 --name web -d nginx", "-d"),
        ("docker run -dp 127.0.0.1:3000:3000 getting-started", "-d"),
        ("docker run -itd ubuntu", "-d"),
        ("sudo podman run --detach=true nginx", "--detach=true"),
    ] {
        assert_eq!(problem(add(command)), DraftProblem::Detached(option.into()), "{command}");
    }
    for command in [
        "docker compose up",
        "docker compose up --build web",
        "docker run --rm -it -p 8080:80 nginx",
        "docker run mailhog -d",
        "docker run -e d -v a:b worker date -d now",
        "docker compose up && node a.js -d",
        // The database runs in the background, and what comes last stays in front.
        "docker compose up -d && npm run dev",
        "docker compose up -d db; docker compose logs -f",
    ] {
        add(command).unwrap_or_else(|error| panic!("{command}: {error}"));
    }
}

#[test]
fn a_folder_must_be_there() {
    let laptop = Laptop::new();
    fs::write(laptop.dir("file"), "").unwrap();
    for dir in [laptop.dir("gone"), laptop.dir("file"), "ledgerly".into(), "~nobody/x".into(), "".into()] {
        let draft = Draft { dir: dir.clone(), ..laptop.draft("Web") };
        assert_eq!(problem(laptop.store().add(draft)), DraftProblem::NoFolder(dir));
    }
}

#[test]
fn a_folder_that_text_cannot_hold_is_an_error() {
    let laptop = Laptop::new();
    let dir = laptop.root.path().join(std::ffi::OsStr::from_bytes(b"caf\xe9"));
    fs::create_dir(&dir).unwrap();
    let result = laptop.store().add(Draft { dir, ..laptop.draft("Web") });
    assert!(matches!(result, Err(StoreError::File { .. })), "{result:?}");
    assert_eq!(laptop.store().load().unwrap(), Saved::default());
}

#[test]
fn an_update_keeps_the_id_and_the_place() {
    let laptop = Laptop::new();
    let store = laptop.store();
    let first = store.add(laptop.draft("Ledgerly")).unwrap();
    let second = store.add(laptop.draft("Payroll")).unwrap();
    let change = Draft { dir: laptop.dir("payroll"), port: Some(port(4000)), ..laptop.draft("LEDGERLY") };
    let changed = store.update(&first.id, change).unwrap();
    assert_eq!((changed.id.as_str(), changed.name.as_str()), ("ledgerly", "LEDGERLY"));
    assert_eq!(store.load().unwrap().projects, [changed, second.clone()]);

    let same_name = store.update(&second.id, laptop.draft("ledgerly"));
    assert_eq!(problem(same_name), DraftProblem::NameTaken("LEDGERLY".into()));
    let nobody = ProjectId::from_name("nobody");
    assert!(matches!(store.update(&nobody, laptop.draft("x")), Err(StoreError::Unknown(id)) if id == nobody));
}

#[test]
fn a_project_without_its_folder_can_still_be_renamed() {
    let laptop = Laptop::new();
    let store = laptop.store();
    let project = store.add(laptop.draft("Ledgerly")).unwrap();
    fs::remove_dir(laptop.dir("ledgerly")).unwrap();
    assert_eq!(store.update(&project.id, laptop.draft("Old")).unwrap().name, "Old");
    let elsewhere = Draft { dir: laptop.dir("gone"), ..laptop.draft("Old") };
    assert_eq!(problem(store.update(&project.id, elsewhere)), DraftProblem::NoFolder(laptop.dir("gone")));
}

#[test]
fn a_removed_project_is_gone_and_its_folder_stays() {
    let laptop = Laptop::new();
    let store = laptop.store();
    let project = store.add(laptop.draft("Ledgerly")).unwrap();
    assert_eq!(store.remove(&project.id).unwrap(), project);
    assert_eq!(store.load().unwrap(), Saved::default());
    assert!(project.dir.is_dir());
    assert!(matches!(store.remove(&project.id), Err(StoreError::Unknown(id)) if id == project.id));
}

#[test]
fn port_names_that_are_saved_already_stay() {
    let laptop = Laptop::new();
    let store = laptop.store();
    let names = |list: &[(u16, &str)]| list.iter().map(|(p, n)| (port(*p), (*n).to_owned())).collect();
    assert_eq!(store.add_port_names(&names(&[(5432, "database"), (6379, "cache")])).unwrap(), 2);
    assert_eq!(store.add_port_names(&names(&[(5432, "other"), (8080, "proxy")])).unwrap(), 1);
    let expected = names(&[(5432, "database"), (6379, "cache"), (8080, "proxy")]);
    assert_eq!(store.load().unwrap().port_names, expected);
}

#[test]
fn a_change_that_changes_nothing_keeps_the_file_and_its_comments() {
    let laptop = Laptop::new();
    let text = format!("# my own comment\n{ONE_PROJECT}\n[port_names]\n80 = \"web\"\n");
    laptop.write(&text);
    laptop.store().set_settings(Settings::default()).unwrap();
    laptop.store().add_port_names(&BTreeMap::from([(port(80), "other".into())])).unwrap();
    assert_eq!(laptop.text(), text);
}

#[test]
fn mistakes_are_named_with_their_line_and_never_overwritten() {
    let laptop = Laptop::new();
    let with = |line: &str| format!("{ONE_PROJECT}{line}\n");
    for (text, line, hint) in [
        ("version = 1\nproject = [\n".to_owned(), 2, ""),
        ("version = 1\ntray = true\n".to_owned(), 2, "tray"),
        ("version = 1\n\n[settings]\ntray_ikon = true\n".to_owned(), 4, "tray_ikon"),
        ("version = \"1\"\n".to_owned(), 1, "string"),
        ("\nversion = 0\n".to_owned(), 2, "version"),
        ("version = 1\n[port_names]\n5432 = \"db\"\n99999 = \"x\"\n".to_owned(), 4, ""),
        (with("prot = 3000"), 8, "prot"),
        (with("port = 0"), 8, ""),
        (with("port = \"3000\""), 8, "3000"),
        (with("auto_sleep_minutes = 0"), 8, ""),
        (ONE_PROJECT.replace("\"web\"", "\"Web/1\""), 4, "Web/1"),
        (ONE_PROJECT.replace("/srv/web", "srv/web"), 6, "srv/web"),
        (ONE_PROJECT.replace("/srv/web", "~ali/web"), 6, "~ali/web"),
        (ONE_PROJECT.replace("\"Web\"", "\" \""), 5, "name"),
        (ONE_PROJECT.replace("npm run dev", ""), 7, "command"),
        (ONE_PROJECT.replace("command", "comand"), 7, "comand"),
        (ONE_PROJECT.replace("command = \"npm run dev\"\n", ""), 3, "command"),
        (format!("{ONE_PROJECT}\n{}", &ONE_PROJECT[13..]), 10, "\"web\""),
    ] {
        laptop.write(&text);
        let store = laptop.store();
        let message = match store.load() {
            Err(StoreError::Broken { path, message }) if path == laptop.file() => message,
            other => panic!("{text}\n{other:?}"),
        };
        assert!(message.starts_with(&format!("line {line}: ")), "{text}\n{message}");
        assert!(message.contains(hint) && !message.contains('\n'), "{text}\n{message}");

        let id = ProjectId::from_name("web");
        assert!(matches!(store.add(laptop.draft("New")), Err(StoreError::Broken { .. })));
        assert!(matches!(store.update(&id, laptop.draft("New")), Err(StoreError::Broken { .. })));
        assert!(matches!(store.remove(&id), Err(StoreError::Broken { .. })));
        assert!(matches!(
            store.set_settings(Settings { tray_icon: true, ..Settings::default() }),
            Err(StoreError::Broken { .. })
        ));
        assert_eq!(laptop.text(), text);
    }
}

#[test]
fn a_file_that_is_not_text_is_a_mistake_too() {
    let laptop = Laptop::new();
    laptop.write(b"version = 1\n# caf\xe9\n");
    match laptop.store().load() {
        Err(StoreError::Broken { message, .. }) => assert!(message.starts_with("line 2: "), "{message}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_file_of_a_newer_version_is_left_alone() {
    let laptop = Laptop::new();
    let text = "version = 2\nnew_things = true\n";
    laptop.write(text);
    assert!(matches!(laptop.store().load(), Err(StoreError::TooNew(path)) if path == laptop.file()));
    assert!(matches!(laptop.store().add(laptop.draft("New")), Err(StoreError::TooNew(_))));
    assert_eq!(laptop.text(), text);
}

#[test]
fn a_file_written_by_hand_may_use_the_home_folder_and_leave_things_out() {
    let laptop = Laptop::new();
    laptop.write("[[project]]\nid = 'web'\nname = \"We\\nb\"\ndir = '~/Dev/web/'\ncommand = 'npm start'\n");
    let saved = laptop.store().load().unwrap();
    assert_eq!(saved.projects[0].dir, std::env::home_dir().unwrap().join("Dev/web"));
    assert_eq!(saved.projects[0].name, "We b");
}

#[test]
fn two_windows_at_once_lose_nothing() {
    let laptop = Laptop::new();
    thread::scope(|scope| {
        for window in ["left", "right"] {
            let laptop = &laptop;
            scope.spawn(move || {
                for number in 0..20 {
                    laptop.store().add(laptop.draft(&format!("{window} {number}"))).unwrap();
                }
            });
        }
    });
    let saved = laptop.store().load().unwrap();
    let ids: std::collections::HashSet<_> = saved.projects.iter().map(|project| &project.id).collect();
    assert_eq!((saved.projects.len(), ids.len()), (40, 40));
}

#[test]
fn another_program_with_the_lock_means_busy() {
    let laptop = Laptop::new();
    laptop.store().add(laptop.draft("Ledgerly")).unwrap();
    // `cat` answers only once `flock` has the lock, and ends when its input does.
    let mut lock = laptop.file().into_os_string();
    lock.push(".lock");
    let mut holder = Command::new("flock")
        .arg(&lock)
        .arg("cat")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = holder.stdin.take().unwrap();
    input.write_all(b"ready\n").unwrap();
    BufReader::new(holder.stdout.take().unwrap()).read_line(&mut String::new()).unwrap();

    assert!(matches!(laptop.store().add(laptop.draft("Payroll")), Err(StoreError::Busy)));
    assert_eq!(laptop.store().load().unwrap().projects.len(), 1, "reading needs no lock");
    drop(input);
    holder.wait().unwrap();
    laptop.store().add(laptop.draft("Payroll")).unwrap();
}

#[test]
fn only_the_user_can_read_the_file() {
    let laptop = Laptop::new();
    laptop.store().add(laptop.draft("Ledgerly")).unwrap();
    let folder = laptop.file().parent().unwrap().to_owned();
    assert_eq!((mode(&folder), mode(folder.parent().unwrap())), (0o700, 0o700));
    let names = || {
        let mut names: Vec<_> =
            fs::read_dir(&folder).unwrap().map(|file| file.unwrap().file_name()).collect();
        names.sort();
        names
    };
    assert_eq!(names(), ["projects.toml", "projects.toml.lock"]);
    for name in names() {
        assert_eq!(mode(&folder.join(name)), 0o600);
    }

    // What a crash in the middle of saving leaves behind.
    fs::write(folder.join("projects.toml.new"), "half a fi").unwrap();
    fs::set_permissions(laptop.file(), fs::Permissions::from_mode(0o644)).unwrap();
    laptop.store().add(laptop.draft("Payroll")).unwrap();
    assert_eq!(names(), ["projects.toml", "projects.toml.lock"]);
    assert_eq!(mode(&laptop.file()), 0o600);
}

#[test]
fn a_linked_file_is_replaced_where_it_lives() {
    let laptop = Laptop::new();
    let dotfiles = laptop.dir("dotfiles");
    fs::create_dir(&dotfiles).unwrap();
    fs::create_dir_all(laptop.file().parent().unwrap()).unwrap();
    symlink("../../dotfiles/link.toml", laptop.file()).unwrap();
    symlink("projects.toml", dotfiles.join("link.toml")).unwrap();

    // First through a link to nothing, then through a link to a file.
    for name in ["Ledgerly", "Payroll"] {
        laptop.store().add(laptop.draft(name)).unwrap();
        assert!(laptop.file().is_symlink() && dotfiles.join("link.toml").is_symlink());
    }
    let real = ProjectStore::new(dotfiles.join("projects.toml")).load().unwrap();
    assert_eq!(real.projects.len(), 2);
}

#[test]
fn an_unchanged_file_is_not_read_again() {
    let laptop = Laptop::new();
    let store = laptop.store();
    let mut seen = None;
    assert_eq!(store.load_if_changed(&mut seen).unwrap(), Some(Saved::default()));
    assert_eq!(store.load_if_changed(&mut seen).unwrap(), None, "still missing");

    store.add(laptop.draft("Ledgerly")).unwrap();
    assert_eq!(store.load_if_changed(&mut seen).unwrap().unwrap().projects.len(), 1);
    assert_eq!(store.load_if_changed(&mut seen).unwrap(), None);

    laptop.write("version = 1\nmistake");
    for _ in 0..2 {
        assert!(matches!(store.load_if_changed(&mut seen), Err(StoreError::Broken { .. })));
    }
    laptop.write(ONE_PROJECT);
    assert_eq!(store.load_if_changed(&mut seen).unwrap().unwrap().projects[0].id.as_str(), "web");

    fs::remove_file(laptop.file()).unwrap();
    assert_eq!(store.load_if_changed(&mut seen).unwrap(), Some(Saved::default()));
    assert_eq!(store.load_if_changed(&mut seen).unwrap(), None);
}

#[test]
fn trouble_with_the_disk_is_told_and_changes_nothing() {
    let laptop = Laptop::new();
    // A folder where the file should be: it can be neither read nor replaced.
    fs::create_dir_all(laptop.file()).unwrap();
    assert!(matches!(laptop.store().load(), Err(StoreError::File { .. })));
    assert!(matches!(laptop.store().add(laptop.draft("Web")), Err(StoreError::File { .. })));
    // A file where the folder should be.
    let store = ProjectStore::new(laptop.dir("ledgerly/file/projects.toml"));
    fs::write(laptop.dir("ledgerly/file"), "").unwrap();
    assert!(matches!(store.add(laptop.draft("Web")), Err(StoreError::File { .. })));
}
