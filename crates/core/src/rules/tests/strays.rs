use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::Duration,
};

use super::{
    laptops::{self, LEDGERLY, NODE},
    look, look_with, numbers, pids,
};
use crate::{
    Agent, Origin, ProjectState, Stray,
    testing::{FakeFolders, FakeLinux, port, project},
    traits::Folders,
};

/// The only dev server on a laptop.
fn only(linux: &FakeLinux) -> Stray {
    let mut strays = look(linux, &[]).strays;
    assert_eq!(strays.len(), 1, "{strays:?}");
    strays.remove(0)
}

#[test]
fn npm_run_dev_in_a_terminal_is_one_dev_server_with_all_its_helpers() {
    let stray = only(&laptops::npm_in_a_terminal());
    assert_eq!(
        (stray.key.pid, stray.name.as_str(), stray.command.as_str()),
        (3000, "ledgerly", "npm run dev")
    );
    assert_eq!(pids(&stray), [3000, 3001, 3002, 3003, 3004]);
    assert_eq!((numbers(&stray.ports), &stray.origin), (vec![3000], &Origin::Terminal));
    assert_eq!(stray.memory, (5 * 40 + 10) << 20, "the shared part counts once");
    assert!(!stray.left_running, "its terminal is open");
}

#[test]
fn a_server_that_an_ai_tool_started_was_left_running_once_the_tool_is_gone() {
    let at_work = only(&laptops::claude_code_at_work());
    assert_eq!(pids(&at_work), [2999, 3000, 3001, 3002, 3003, 3004], "with the shell around the command");
    assert_eq!((at_work.command.as_str(), at_work.left_running), ("npm run dev", false));
    assert_eq!(at_work.origin, Origin::Agent(Agent::ClaudeCode), "the mark wins over the terminal");

    let linux = laptops::left_by_claude_code();
    let left = only(&linux);
    assert_eq!((left.key.pid, left.command.as_str(), left.left_running), (3000, "npm run dev", true));
    assert_eq!(left.origin, Origin::Agent(Agent::ClaudeCode));

    linux.state().visitors.insert(port(3000), 1);
    assert!(!only(&linux).left_running, "somebody looks at it");
}

#[test]
fn a_young_server_was_not_left_running_yet() {
    for (seconds, left_running) in [(119, false), (120, true)] {
        let linux = FakeLinux::new();
        let builder = linux.process(3000, 900, "node").args(&["node", "server.js"]).exe(NODE).cwd(LEDGERLY);
        builder.age(Duration::from_secs(seconds));
        linux.listen(3000, 3000);
        assert_eq!(only(&linux).left_running, left_running, "{seconds}");
    }
}

/// A server without a terminal, editor or AI tool above it, in this cgroup.
fn orphan_in(cgroup: &str) -> Stray {
    let linux = FakeLinux::new();
    linux.process(3000, 900, "node").args(&["node", "server.js"]).exe(NODE).cwd(LEDGERLY);
    linux.listen(3000, 3000);
    linux.state().snapshot.listeners[0].cgroup = Some(cgroup.into());
    only(&linux)
}

#[test]
fn a_service_that_somebody_set_up_was_not_left_running() {
    let own = "/user.slice/user-1000.slice/user@1000.service/app.slice";
    for service in ["ledgerly.service", "run-u42.service", "web.slice/ledgerly@2.service/worker"] {
        assert!(!orphan_in(&format!("{own}/{service}")).left_running, "{service}");
    }
    assert!(!orphan_in("/system.slice/ledgerly.service").left_running, "with `User=ali`");

    // What people start by hand ends up in these.
    for group in [
        "app-org.gnome.Terminal.slice/vte-spawn-0d5a.scope",
        "app-org.gnome.Terminal.slice/gnome-terminal-server.service",
        "app-org.kde.konsole@a2c41.service",
        "app-guake@autostart.service",
        "dbus-:1.2-org.gnome.Ptyxis@0.service",
        "dbus.service",
        "tmux.service",
        "emacs.service",
        "code-tunnel.service",
    ] {
        assert!(orphan_in(&format!("{own}/{group}")).left_running, "{group}");
    }
    assert!(orphan_in("/user.slice/user-1000.slice/session-c2.scope").left_running, "Cinnamon");
    assert!(orphan_in("/user.slice/user-1000.slice/user@1000.service/init.scope").left_running);
}

#[test]
fn pm2_keeps_servers_running_and_is_not_part_of_them() {
    let linux = FakeLinux::new();
    let daemon = "PM2 v7.1.4: God Daemon (/home/ali/.pm2)";
    linux.process(2000, 900, "PM2 v7.1.4: God").args(&[daemon]).exe(NODE).cwd(LEDGERLY);
    let app = "node /home/ali/Dev/ledgerly/server.js";
    linux.process(3000, 2000, "node /home/ali/").args(&[app]).exe(NODE).cwd(LEDGERLY);
    linux.listen(3000, 3000);
    let stray = only(&linux);
    assert_eq!((pids(&stray), stray.command.as_str()), (vec![3000], app));
    assert_eq!((stray.origin, stray.left_running), (Origin::App("PM2".into()), false));

    // With several copies of a server, the daemon holds the port for them.
    linux.listen(2000, 3000);
    linux.state().snapshot.listeners.swap(0, 1);
    assert_eq!(pids(&only(&linux)), [3000]);
}

#[test]
fn an_ai_tool_that_runs_in_node_is_never_part_of_a_dev_server() {
    for args in [
        vec!["node", "/home/ali/.nvm/versions/node/v22.11.0/bin/gemini"],
        vec!["node", "/usr/lib/node_modules/@openai/codex/bin/codex.js"],
        vec!["/home/ali/.local/bin/cursor-agent", "--use-system-ca", "/x/index.js"],
        vec!["node", "/usr/lib/node_modules/@anthropic-ai/claude-code/cli.js"],
    ] {
        let linux = FakeLinux::new();
        linux.process(2000, 900, "node").args(&args).exe(NODE).cwd(LEDGERLY);
        linux.process(3000, 2000, "node").args(&["node", "server.js"]).exe(NODE).cwd(LEDGERLY);
        linux.listen(2000, 4100).listen(3000, 3000);
        let stray = only(&linux);
        assert_eq!((pids(&stray), stray.left_running), (vec![3000], false), "{args:?}");
        assert!(matches!(stray.origin, Origin::Agent(_)), "{args:?}: {:?}", stray.origin);
    }
}

#[test]
fn servers_that_were_started_together_are_one() {
    let stray = only(&laptops::two_servers_under_concurrently());
    assert_eq!((stray.key.pid, stray.name.as_str(), stray.processes.len()), (3000, "shop", 7));
    assert_eq!(numbers(&stray.ports), [4000, 5173, 24678]);
}

#[test]
fn a_server_that_starts_another_server_is_one_with_it() {
    let linux = FakeLinux::new();
    linux.process(3000, 900, "node").args(&["node", "server.js"]).exe(NODE).cwd(LEDGERLY);
    linux.process(3001, 3000, "node").args(&["node", "mail.js"]).exe(NODE).cwd(LEDGERLY);
    linux.process(3002, 3000, "node").args(&["node", "worker.js"]).exe(NODE).cwd(LEDGERLY);
    linux.listen(3001, 1025).listen(3000, 3000);
    let stray = only(&linux);
    assert_eq!((pids(&stray), numbers(&stray.ports)), (vec![3000, 3001, 3002], vec![1025, 3000]));
}

#[test]
fn a_program_that_starts_several_others_is_not_a_package_runner() {
    let linux = FakeLinux::new();
    for (pid, parent, script) in [(3000, 900, "dev.js"), (3001, 3000, "server.js"), (3002, 3000, "jobs.js")] {
        linux.process(pid, parent, "node").args(&["node", script]).exe(NODE).cwd(LEDGERLY);
    }
    linux.listen(3001, 3000);
    assert_eq!(pids(&only(&linux)), [3001]);
}

#[test]
fn a_server_with_a_terminal_in_it_is_not_one_with_what_somebody_starts_there() {
    let linux = FakeLinux::new();
    linux.process(3000, 900, "node").args(&["node", "notebook.js"]).exe(NODE).cwd(LEDGERLY);
    laptops::shell(&linux, 3001, 3000);
    linux.process(3002, 3001, "node").args(&["node", "server.js"]).exe(NODE).cwd(LEDGERLY);
    linux.listen(3000, 8888).listen(3002, 3000);
    let mut found: Vec<_> = look(&linux, &[]).strays.iter().map(pids).collect();
    found.sort();
    assert_eq!(found, [[3000], [3002]]);
}

#[test]
fn a_terminal_that_nobody_knows_is_a_terminal_too() {
    let linux = FakeLinux::new();
    linux.process(2000, 900, "newterm").exe("/opt/newterm/newterm");
    laptops::shell(&linux, 2001, 2000);
    linux.process(3000, 2001, "node").args(&["node", "server.js"]).exe(NODE).cwd(LEDGERLY);
    linux.listen(3000, 3000);
    let stray = only(&linux);
    assert_eq!((stray.origin, stray.left_running), (Origin::Terminal, false));
}

#[test]
fn nothing_that_kennel_runs_is_a_dev_server_outside_kennel() {
    let linux = laptops::run_by_kennel();
    linux.process(5002, 5001, "node").args(&["node", "mail.js"]).exe(NODE).cwd(LEDGERLY);
    linux.listen(5002, 1025);
    let strays = look(&linux, &[]).strays;
    let tops: Vec<u32> = strays.iter().map(|stray| stray.key.pid).collect();
    assert_eq!(tops, [5002, 6000], "a helper that left the group, and the second copy");
}

#[test]
fn a_server_from_the_terminal_in_an_editor_belongs_to_the_editor() {
    let stray = only(&laptops::terminal_in_vs_code());
    assert_eq!(stray.origin, Origin::App("VS Code".into()));
    assert_eq!((pids(&stray), stray.left_running), (vec![3000, 3001], false));
    assert_eq!(stray.command, "python3 manage.py runserver");
}

#[test]
fn what_else_runs_in_the_same_shell_is_left_alone() {
    let linux = laptops::npm_in_a_terminal();
    linux.process(3500, 2001, "node").args(&["node", "seed.js"]).exe(NODE).cwd(LEDGERLY);
    linux.process(3600, 2001, "node").args(&["node", "api.js"]).exe(NODE).cwd(LEDGERLY);
    linux.listen(3600, 4000);
    let strays = look(&linux, &[]).strays;
    let found: Vec<_> = strays.iter().map(|stray| (stray.command.as_str(), pids(stray))).collect();
    assert_eq!(found, [("npm run dev", (3000..3005).collect()), ("node api.js", vec![3600])]);
}

#[test]
fn a_script_with_several_jobs_is_not_part_of_one_of_them_until_the_others_end() {
    let linux = FakeLinux::new();
    linux.process(3000, 900, "bash").args(&["bash", "./dev.sh"]).exe("/usr/bin/bash").cwd(LEDGERLY);
    linux.process(3001, 3000, "node").args(&["node", "server.js"]).exe(NODE).cwd(LEDGERLY);
    let other = linux.process(3002, 3000, "node").args(&["node", "jobs.js"]).exe(NODE).cwd(LEDGERLY);
    linux.listen(3001, 3000);
    assert_eq!(only(&linux).key.pid, 3001);
    other.uses(0, 0, 0.0);
    let stray = only(&linux);
    assert_eq!((stray.key.pid, stray.command.as_str()), (3000, "bash ./dev.sh"));
}

#[test]
fn programs_built_in_the_project_are_dev_servers_too() {
    let api = "/home/ali/Dev/api";
    for (exe, args, command) in [
        (
            "/home/ali/Dev/api/target/debug/api",
            vec!["target/debug/api", "--port", "80"],
            "./target/debug/api --port 80",
        ),
        ("/home/ali/Dev/api/target/debug/studio", vec!["target/debug/studio"], "./target/debug/studio"),
        ("/tmp/go-build123/b001/exe/api", vec!["/tmp/go-build123/b001/exe/api"], "go run ."),
        ("/home/ali/.cache/go-build/ab/cd-d/api", vec!["/home/ali/.cache/go-build/ab/cd-d/api"], "go run ."),
    ] {
        let linux = FakeLinux::new();
        let name = args[0].rsplit('/').next().unwrap();
        linux.process(3000, 900, name).args(&args).exe(exe).cwd(api);
        linux.listen(3000, 8080);
        assert_eq!(only(&linux).command, command);
    }
    let linux = FakeLinux::new();
    linux.process(3000, 900, "syncthing").exe("/usr/bin/syncthing").cwd(api);
    linux.listen(3000, 8384);
    assert_eq!(look(&linux, &[]).strays, [], "a program from elsewhere is an app");
}

#[test]
fn the_main_port_is_the_one_people_visit() {
    for (args, ports, expected) in [
        (vec!["node", "server.js"], vec![9229, 40001, 5000, 3000], [3000, 5000, 9229, 40001]),
        (vec!["node", "server.js", "--port=5000"], vec![9229, 40001, 5000, 3000], [5000, 3000, 9229, 40001]),
        (vec!["node", "server.js"], vec![9230, 9229, 40001, 40000], [40000, 9229, 9230, 40001]),
        (vec!["node", "--inspect=9229", "app.js"], vec![9229, 40001, 5000, 3000], [3000, 5000, 9229, 40001]),
    ] {
        let linux = FakeLinux::new();
        linux.process(3000, 900, "node").args(&args).exe(NODE).cwd(LEDGERLY);
        for port in ports {
            linux.listen(3000, port);
        }
        assert_eq!(numbers(&only(&linux).ports), expected, "{args:?}");
        let saved = look(&linux, &[project("Ledgerly", "npm run dev", 40001)]);
        assert_eq!(saved.projects[0].ports[0], port(40001), "the saved port wins");
    }
}

#[test]
fn a_saved_project_that_runs_in_a_terminal_runs_elsewhere() {
    let overview = look(&laptops::npm_in_a_terminal(), &[project("Ledgerly", "npm run dev", None)]);
    let (view, stray) = (&overview.projects[0], &overview.strays[0]);
    assert_eq!(stray.saved_as.as_ref(), Some(&view.project.id), "by its command");
    assert_eq!(view.state, ProjectState::Elsewhere(Origin::Terminal));
    assert_eq!(
        (numbers(&view.ports), view.memory, view.since),
        (vec![3000], stray.memory, Some(stray.since))
    );
    assert_eq!(view.port_taken_by, None);

    let other = look(&laptops::npm_in_a_terminal(), &[project("Ledgerly", "npm start", 4000)]);
    assert_eq!((&other.strays[0].saved_as, &other.projects[0].state), (&None, &ProjectState::Off));
}

#[test]
fn every_dev_server_is_one_saved_project_and_the_port_says_more_than_the_command() {
    let linux = laptops::npm_in_a_terminal();
    laptops::next_js(&linux, 4000, 2001, LEDGERLY, 3001);
    let saved = |name: &str, command: &str, port: Option<u16>, dir: &str| {
        let mut project = project(name, command, port);
        project.dir = dir.into();
        project
    };
    let same = "npm run dev";
    for (projects, expected) in [
        (vec![saved("a", same, None, LEDGERLY)], [Some("a"), None]),
        (
            vec![saved("a", same, None, LEDGERLY), saved("b", "npm start", Some(3000), LEDGERLY)],
            [Some("b"), Some("a")],
        ),
        (
            vec![saved("a", same, Some(3001), "/home/ali/Dev"), saved("b", same, Some(3001), LEDGERLY)],
            [None, Some("b")],
        ),
    ] {
        let mut strays = look(&linux, &projects).strays;
        strays.sort_by_key(|stray| stray.key);
        let found: Vec<_> =
            strays.iter().map(|stray| stray.saved_as.as_ref().map(crate::ProjectId::as_str)).collect();
        assert_eq!(found, expected, "{projects:?}");
    }
}

#[test]
fn two_projects_in_one_repository_are_told_apart() {
    let saved = |name: &str, folder: &str, port: Option<u16>| {
        let mut project = project(name, "npm run dev", port);
        project.dir = folder.into();
        project
    };
    let projects = [
        saved("Shop", "/home/ali/Dev/shop", None),
        saved("Api", "/home/ali/Dev/shop/api", None),
        saved("Web", "/home/ali/Dev/shop/web", Some(3000)),
    ];
    let overview = look(&laptops::monorepo(), &projects);
    let states: Vec<_> = overview.projects.iter().map(|view| (&view.state, numbers(&view.ports))).collect();
    let elsewhere = ProjectState::Elsewhere(Origin::Terminal);
    assert_eq!(states, [(&ProjectState::Off, vec![]), (&elsewhere, vec![4000]), (&elsewhere, vec![3000])]);
    let commands: Vec<&str> = overview.strays.iter().map(|stray| stray.command.as_str()).collect();
    assert_eq!(commands, ["cd web && npm run dev", "cd api && npm run dev"], "from the project folder");
}

#[test]
fn a_project_that_was_started_from_the_top_of_its_repository_is_found_by_its_port() {
    let shop = "/home/ali/Dev/shop";
    let packages = Packages(&[shop, "/home/ali/Dev/shop/api", "/home/ali/Dev/shop/web"]);
    let started = |args: &[&str]| {
        let linux = FakeLinux::new();
        laptops::terminal(&linux);
        linux.process(3000, 2001, "node").args(args).exe(NODE).cwd(shop);
        linux.process(3001, 3000, "node").args(&["node", "vite.js"]).exe(NODE).cwd(&format!("{shop}/web"));
        linux.listen(3001, 5173).listen(3001, 24678);
        linux
    };
    let saved = |name: &str, folder: &str, command: &str, port: Option<u16>| {
        let mut project = project(name, command, port);
        project.dir = folder.into();
        project
    };
    let projects = [
        saved("Shop", shop, "pnpm dev", None),
        saved("Web", "/home/ali/Dev/shop/web", "pnpm dev", Some(5173)),
    ];
    let runs = |linux: &FakeLinux| {
        let overview = look_with(linux, &projects, &BTreeMap::new(), &packages);
        overview.projects.into_iter().map(|view| view.state != ProjectState::Off).collect::<Vec<_>>()
    };
    let one = started(&["node", "/usr/bin/pnpm", "--filter", "web", "dev"]);
    assert_eq!(runs(&one), [false, true]);
    assert_eq!(runs(&started(&["node", "/usr/bin/pnpm", "dev"])), [true, false], "its own command");
    // To stop the web server would stop the other one too.
    one.process(3002, 3000, "node").args(&["node", "api.js"]).exe(NODE).cwd(&format!("{shop}/api"));
    one.listen(3002, 4000);
    assert_eq!(runs(&one), [false, false]);
}

/// Projects inside other projects, as in a repository with several packages.
struct Packages<'a>(&'a [&'a str]);

impl Folders for Packages<'_> {
    fn root_of(&self, dir: &Path) -> Option<PathBuf> {
        let around = self.0.iter().filter(|root| dir.starts_with(root));
        around.max_by_key(|root| root.len()).map(PathBuf::from)
    }

    fn name_of(&self, root: &Path) -> String {
        FakeFolders.name_of(root)
    }

    fn exists(&self, _dir: &Path) -> bool {
        true
    }
}

#[test]
fn projects_with_the_same_name_show_where_they_are() {
    let linux = FakeLinux::new();
    let folders = ["/home/ali/shop/web", "/home/ali/blog/web", "/home/ali/blog/web", "/home/ali/api"];
    for (pid, dir) in (3000..).zip(folders) {
        linux.process(pid, 900, "node").args(&["node", "server.js"]).exe(NODE).cwd(dir);
        linux.listen(pid, pid as u16);
    }
    let strays = look_with(&linux, &[], &BTreeMap::new(), &Packages(&folders)).strays;
    let names: Vec<&str> = strays.iter().map(|stray| stray.name.as_str()).collect();
    assert_eq!(names, ["web (shop)", "web (blog)", "web (blog)", "api"]);
}

#[test]
fn a_command_for_a_whole_repository_is_one_dev_server() {
    let linux = laptops::two_servers_under_concurrently();
    let packages = Packages(&["/home/ali/Dev/shop", "/home/ali/Dev/shop/api", "/home/ali/Dev/shop/web"]);
    let strays = look_with(&linux, &[], &BTreeMap::new(), &packages).strays;
    assert_eq!((strays.len(), strays[0].command.as_str()), (1, "npm run dev"));
    assert_eq!(strays[0].dir, Path::new("/home/ali/Dev/shop"));

    // The same servers with nothing in common but the tool that started them.
    let strangers = Packages(&["/home/ali/Dev/shop/api", "/home/ali/Dev/shop/web"]);
    let strays = look_with(&linux, &[], &BTreeMap::new(), &strangers).strays;
    let tops: Vec<u32> = strays.iter().map(|stray| stray.key.pid).collect();
    assert_eq!(tops, [3011, 3021]);

    // One of the servers belongs to another project, so the tool is not part of either.
    linux.process(3030, 3002, "node").args(&["node", "blog.js"]).exe(NODE).cwd("/home/ali/Dev/blog");
    linux.listen(3030, 4321);
    let tops: Vec<u32> = look(&linux, &[]).strays.iter().map(|stray| stray.key.pid).collect();
    assert_eq!(tops, [3010, 3020, 3030]);
}

#[test]
fn hostile_names_are_made_harmless() {
    let linux = FakeLinux::new();
    let dir = "/home/ali/Dev/\u{1b}[2Jevil\u{202e}\n";
    let long = "x".repeat(5000);
    linux.process(3000, 900, "node").args(&["node", "a b.js", "it's\n\u{7}", &long]).exe(NODE).cwd(dir);
    linux.process(3001, 900, "node\u{1b}[0m").args(&[]).exe(NODE).cwd("/home/ali/Dev/\u{200b}");
    linux.process(3002, 900, "").args(&["", ""]).cwd("/").uses(90, 0, 0.0);
    linux.listen(3000, 3000).listen(3001, 3001).listen(3002, 3002);
    let overview = look(&linux, &[]);
    let texts = overview.strays.iter().flat_map(|stray| [&stray.name, &stray.command]);
    for text in texts.chain(overview.groups.iter().map(|group| &group.name)).chain([&overview.headline.text])
    {
        assert!(!text.is_empty() && text.chars().count() <= 300, "{text:?}");
        assert!(
            !text.contains(|character: char| character.is_control() || character == '\u{202e}'),
            "{text:?}"
        );
    }
    assert!(overview.strays.iter().any(|stray| stray.command.starts_with(r"node 'a b.js' 'it'\''s ' xxx")));
}
