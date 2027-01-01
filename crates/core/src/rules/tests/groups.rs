use super::{laptops, look};
use crate::{
    AppGroup, GroupKind,
    testing::{FakeLinux, UID, project},
};

fn groups(linux: &FakeLinux) -> Vec<AppGroup> {
    look(linux, &[project("Ledgerly", "npm run dev", 3000)]).groups
}

fn names(groups: &[AppGroup]) -> Vec<&str> {
    groups.iter().map(|group| group.name.as_str()).collect()
}

/// The name that an app gets with this program, arguments and folder.
fn named(name: &str, exe: &str, args: &[&str], cwd: &str) -> String {
    let linux = FakeLinux::new();
    linux.process(3000, 900, name).exe(exe).args(args).cwd(cwd).uses(100, 0, 0.0);
    groups(&linux).remove(0).name
}

#[test]
fn an_app_with_thirty_processes_is_one_group_and_its_shared_memory_counts_once() {
    let groups = groups(&laptops::desktop());
    assert_eq!(names(&groups), ["Chrome", "Bruno", "MintUpdate", "Terminal", "Vim", "Linux and the rest"]);
    let chrome = &groups[0];
    assert_eq!((chrome.processes, chrome.cpu), (30, 31.0));
    assert_eq!(chrome.memory, (100 + 29 * 50 + 200) << 20);
    assert_eq!(groups[5].kind, GroupKind::System);
}

#[test]
fn projects_and_dev_servers_have_groups_of_their_own() {
    let groups = groups(&laptops::run_by_kennel());
    let found: Vec<_> =
        groups.iter().map(|group| (group.name.as_str(), group.memory >> 20, group.processes)).collect();
    assert_eq!(found, [("Ledgerly", 300, 2), ("ledgerly", 210, 5), ("Linux and the rest", 90, 2)]);
    assert_eq!(groups[0].cpu, 12.0);
    assert_eq!(
        names(&self::groups(&laptops::npm_in_a_terminal()))[0],
        "Ledgerly",
        "the name of the saved project"
    );
}

#[test]
fn what_an_ai_tool_or_a_terminal_starts_is_not_counted_as_the_tool() {
    let groups = groups(&laptops::claude_code_at_work());
    let claude = groups.iter().find(|group| group.name == "Claude Code").unwrap();
    assert_eq!((claude.memory >> 20, claude.processes), (500, 1));
    let search = groups.iter().find(|group| group.name == "Rg").unwrap();
    assert_eq!((search.memory >> 20, search.processes), (239 + 10, 2), "with the shell around it");
}

#[test]
fn everything_inside_an_editor_counts_as_the_editor() {
    let groups = groups(&laptops::terminal_in_vs_code());
    assert_eq!(names(&groups), ["VS Code", "payrollx", "Linux and the rest"]);
    assert_eq!(groups[0].processes, 5, "also the shell in its terminal");
}

#[test]
fn apps_have_the_names_that_people_know() {
    for (name, exe, args, cwd, expected) in [
        ("chrome", "/opt/google/chrome/chrome", &[][..], "/", "Chrome"),
        ("GeckoMain", "/usr/lib/firefox/firefox-bin", &[], "/", "Firefox"),
        ("telegram-deskto", "/usr/bin/telegram-desktop", &[], "/", "Telegram"),
        ("soffice.bin", "/usr/lib/libreoffice/program/soffice.bin", &[], "/", "LibreOffice"),
        ("gimp-2.10", "/usr/bin/gimp-2.10", &[], "/", "GIMP"),
        (".code-wrapped", "/nix/store/x/.code-wrapped", &[], "/", "VS Code"),
        ("qemu-system-x86", "/usr/bin/qemu-system-x86_64", &[], "/", "Virtual machine"),
        ("java", "/opt/pycharm-2025.1/jbr/bin/java", &["java"], "/", "PyCharm"),
        (
            "java",
            "/home/ali/.local/share/JetBrains/apps/intellij-idea/jbr/bin/java",
            &["java"],
            "/",
            "IntelliJ IDEA",
        ),
        (
            "java",
            "/usr/lib/jvm/21/bin/java",
            &["java", "-cp", "a.jar", "org.gradle.launcher.GradleDaemon"],
            "/",
            "GradleDaemon",
        ),
        (
            "electron",
            "/usr/lib/electron39/electron",
            &["electron", "/usr/lib/heynote/app.asar"],
            "/",
            "Heynote",
        ),
        ("electron", "/opt/Zettlr/electron", &["electron"], "/", "Zettlr"),
        ("bruno", "/opt/Bruno/bruno", &[], "/", "Bruno"),
        ("syncthing-1.2", "/usr/bin/syncthing-1.2", &[], "/", "Syncthing"),
        (
            "python3",
            "/usr/bin/python3.12",
            &["python3", "/usr/bin/blueman-applet"],
            "/home/ali",
            "Blueman-applet",
        ),
        ("python3", "/usr/bin/python3.12", &["python3", "/usr/share/printer/applet.py"], "/", "Printer"),
        ("python3", "/usr/bin/python3.12", &["python3", "backup.py"], "/home/ali", "Backup"),
        ("node", laptops::NODE, &["node", "scripts/seed.js"], laptops::LEDGERLY, "ledgerly"),
        ("cargo", "/home/ali/.cargo/bin/cargo", &["cargo", "build"], "/home/ali/Dev/api", "api"),
        ("node", laptops::NODE, &["node"], "/home/ali", "Node"),
        ("mintUpdate", "/usr/bin/python3.12", &["mintUpdate"], "/home/ali", "MintUpdate"),
        ("python3", "/usr/bin/python3.12", &["python3", "-I", "-c", "a = '/b/c'"], "/home/ali", "Python"),
        (
            "2.1.358",
            "/home/ali/.local/share/claude/versions/2.1.358",
            &["/home/ali/.local/share/claude/versions/2.1.358", "--daemon"],
            "/",
            "Claude Code",
        ),
        ("redis-server", "/usr/bin/redis-server", &["redis-server *:6379"], "/home/ali", "Redis"),
    ] {
        assert_eq!(named(name, exe, args, cwd), expected, "{name} {args:?}");
    }
}

#[test]
fn small_helpers_only_count_once_they_hold_enough_together() {
    let linux = FakeLinux::new();
    linux.process(3000, 900, "helper").exe("/usr/bin/helper").uses(20, 0, 0.0);
    linux.process(3001, 900, "obsidian").exe("/opt/Obsidian/obsidian").uses(20, 0, 0.0);
    linux.process(3002, 900, "sneaky").exe("/usr/bin/sneaky").uid(UID + 1).uses(900, 0, 0.0);
    assert_eq!(names(&groups(&linux)), ["Obsidian", "Linux and the rest"]);
    linux.process(3003, 900, "helper").exe("/usr/bin/helper").uses(20, 0, 0.0);
    assert_eq!(names(&groups(&linux)), ["Helper", "Obsidian", "Linux and the rest"]);
}

#[test]
fn a_sandbox_around_an_app_is_not_the_app() {
    let linux = FakeLinux::new();
    linux.process(3000, 900, "bwrap").args(&["bwrap", "--args", "40"]).exe("/usr/bin/bwrap").uses(1, 0, 0.0);
    linux.process(3001, 3000, "bwrap").args(&["bwrap", "--args", "40"]).exe("/usr/bin/bwrap").uses(1, 0, 0.0);
    linux.process(3002, 3001, "secrets").exe("/app/bin/secrets").uses(90, 0, 0.0);
    assert_eq!(names(&groups(&linux)), ["Secrets", "Linux and the rest"]);
}

#[test]
fn a_container_that_runs_as_the_user_is_docker() {
    let linux = FakeLinux::new();
    linux.process(700, 1, "containerd-shim").uid(0).uses(12, 0, 0.0);
    linux.process(3000, 700, "node").args(&["node", "/app/server.js"]).exe("/usr/local/bin/node").cwd("/app");
    assert_eq!(names(&groups(&linux)), ["Docker", "Linux and the rest"]);
}
