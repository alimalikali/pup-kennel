//! Pretend laptops, one per situation.

use std::time::Duration;

use crate::{
    Agent, Project, ProjectId, Unit,
    testing::{FakeLinux, project},
};

pub const NODE: &str = "/home/ali/.nvm/versions/node/v22.11.0/bin/node";
pub const LEDGERLY: &str = "/home/ali/Dev/ledgerly";
const PYTHON: &str = "/usr/bin/python3.12";
const CLAUDE_WRAPPER: &str = "source /home/ali/.claude/shell-snapshots/snapshot-bash-17.sh 2>/dev/null || true && \
     eval 'npm run dev' < /dev/null && pwd -P >| /tmp/claude-1f2e-cwd";

/// A laptop, what is saved on it, and the processes that no dev server may ever include.
pub struct Laptop {
    pub name: String,
    pub linux: FakeLinux,
    pub projects: Vec<Project>,
    pub untouchable: Vec<u32>,
}

/// Every laptop in this file.
pub fn all() -> Vec<Laptop> {
    let laptop = |name: &str, linux, untouchable: &[u32]| Laptop {
        name: name.to_owned(),
        linux,
        projects: vec![project("Ledgerly", "npm run dev", 3000)],
        untouchable: [&[1, 900], untouchable].concat(),
    };
    vec![
        laptop("nothing runs", FakeLinux::new(), &[]),
        laptop("npm in a terminal", npm_in_a_terminal(), &[2000, 2001]),
        laptop("Claude Code at work", claude_code_at_work(), &[2000, 2001, 2002]),
        laptop("left by Claude Code", left_by_claude_code(), &[]),
        laptop("two servers", two_servers_under_concurrently(), &[2000, 2001]),
        laptop("VS Code", terminal_in_vs_code(), &[2000, 2010, 2020, 2021, 2022]),
        laptop("services", services(), &[]),
        laptop("desktop", desktop(), &[1000, 1001, 1010, 1011, 1020, 1100, 1101, 1130, 2000, 2001, 2002]),
        laptop("a monorepo", monorepo(), &[2000, 2001, 2002]),
        laptop(
            "a server that opens things",
            server_that_opens_things(),
            &[2000, 2001, 3010, 3011, 3020, 3021, 3030],
        ),
        laptop("a project of Kennel", run_by_kennel(), &[]),
    ]
}

/// Programs by the kernel's name and the command line, and whether a dev server may never include them.
const PROGRAMS: [(&str, &[&str], bool); 26] = [
    ("node", &["node", "server.js"], false),
    ("node", &["/usr/bin/node", "/home/ali/Dev/ledgerly/node_modules/.bin/vite", "--port", "5173"], false),
    ("node", &["node", "/usr/lib/node_modules/@anthropic-ai/claude-code/cli.js"], true),
    ("next-server (v1", &["next-server (v15.1.0)"], false),
    ("npm run dev", &["npm run dev --port 3000"], false),
    ("npm exec", &["npm exec "], false),
    ("sh", &["sh", "-c", "next dev"], false),
    ("sh", &["/bin/sh", "-c", "cd api && npm start"], false),
    ("sh", &["sh", "-c"], true),
    ("bash", &["-bash"], true),
    ("bash", &["bash", "-l", "start.sh"], false),
    ("zsh", &[], true),
    ("turbo", &["turbo", "run", "dev"], false),
    ("make", &["make", "-j4", "dev"], false),
    ("python3", &["python3", "-m", "uvicorn", "app:app"], false),
    ("python3", &["python3", "-m"], false),
    ("java", &["java", "-jar"], false),
    ("api", &["./target/debug/api"], false),
    ("chrome", &["chrome", "--type=renderer"], true),
    ("chrome", &["chrome", "--headless=new"], false),
    ("code", &["/usr/share/code/code"], true),
    ("claude", &["claude"], true),
    ("tmux: server", &["tmux"], true),
    ("cinnamon", &["cinnamon", "--replace"], true),
    ("", &["", " ", "\u{1b}[31mred\n", "\u{202e}"], false),
    ("\u{1f436}\n", &["/opt/\u{1f436}\n/", "-", "--", "'"], false),
];

/// A laptop on which programs started each other by chance. The same number gives the same laptop.
pub fn random(number: u64) -> Laptop {
    let mut last = number;
    let mut pick = |most: usize| {
        last = last.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(last >> 33).unwrap() % most
    };
    let folders = ["/", "/home/ali", "/home/ali/Dev/shop", LEDGERLY, "/home/ali/Dev/ledgerly/api"];
    let linux = FakeLinux::new();
    let mut untouchable = vec![1, 900];
    let mut pids = vec![1, 900];
    for pid in 2000..2070 {
        let (name, args, stands_alone) = PROGRAMS[pick(PROGRAMS.len())];
        let parent = pids[pids.len() - 1 - pick(pids.len().min(12))];
        let mut process = linux.process(pid, parent, name).args(args).cwd(folders[pick(folders.len())]);
        if pick(8) == 0 {
            process = process.uid(0);
        }
        if pick(8) == 0 {
            process.uses(0, 0, 0.0);
        }
        if stands_alone {
            untouchable.push(pid);
        }
        pids.push(pid);
    }
    for port in 3000..3020 {
        linux.listen(pids[pick(pids.len())], port);
    }
    let mut state = linux.state();
    let ended: Vec<u32> = (0..5).map(|_| 2000 + u32::try_from(pick(70)).unwrap()).collect();
    state.snapshot.processes.retain(|process| !ended.contains(&process.key.pid));
    let unreadable = 2000 + u32::try_from(pick(70)).unwrap();
    state.details.retain(|key, _| !ended.contains(&key.pid) && key.pid != unreadable);
    drop(state);
    untouchable.retain(|&pid| pid != unreadable);
    let projects = vec![project("Ledgerly", "npm run dev", 3000), project("Shop", "node server.js", 3001)];
    Laptop { name: format!("random laptop {number}"), linux, projects, untouchable }
}

/// A terminal window (2000) with a shell in it (2001).
pub fn terminal(linux: &FakeLinux) {
    linux.process(2000, 900, "gnome-terminal-").args(&["/usr/libexec/gnome-terminal-server"]);
    shell(linux, 2001, 2000);
}

/// A shell that waits for somebody to type.
pub fn shell(linux: &FakeLinux, pid: u32, parent: u32) {
    linux.process(pid, parent, "bash").args(&["bash"]).exe("/usr/bin/bash").terminal(pid).cwd("/home/ali");
}

/// What `npm` runs a script with.
pub fn script(linux: &FakeLinux, pid: u32, parent: u32, text: &str, dir: &str) {
    linux.process(pid, parent, "sh").args(&["sh", "-c", text]).exe("/usr/bin/dash").cwd(dir);
}

/// The five processes of `npm run dev` in a Next.js project from `first` on. The fourth one listens.
pub fn next_js(linux: &FakeLinux, first: u32, parent: u32, dir: &str, port: u16) {
    let bin = format!("{dir}/node_modules/.bin/next");
    linux.process(first, parent, "npm run dev").args(&["npm run dev"]).exe(NODE).cwd(dir);
    script(linux, first + 1, first, "next dev", dir);
    linux.process(first + 2, first + 1, "node").args(&["node", &bin, "dev"]).exe(NODE).cwd(dir);
    linux
        .process(first + 3, first + 2, "next-server (v1")
        .args(&["next-server (v15.1.0)"])
        .exe(NODE)
        .cwd(dir);
    linux.process(first + 4, first + 3, "node").args(&["node", "/w/postcss.js"]).exe(NODE).cwd(dir);
    linux.listen(first + 3, port);
}

/// Let everything from `first` to `last` carry the mark of an AI tool.
pub fn mark(linux: &FakeLinux, first: u32, last: u32, agent: Agent) {
    for (key, details) in &mut linux.state().details {
        if (first..=last).contains(&key.pid) {
            details.agent = Some(agent);
        }
    }
}

pub fn npm_in_a_terminal() -> FakeLinux {
    let linux = FakeLinux::new();
    terminal(&linux);
    next_js(&linux, 3000, 2001, LEDGERLY, 3000);
    linux
}

/// Claude Code runs `npm run dev` in the background, and a search beside it.
pub fn claude_code_at_work() -> FakeLinux {
    let linux = FakeLinux::new();
    terminal(&linux);
    linux.process(2002, 2001, "claude").args(&["claude"]).cwd(LEDGERLY).uses(500, 50, 3.0);
    linux
        .process(2999, 2002, "bash")
        .args(&["/bin/bash", "-c", CLAUDE_WRAPPER])
        .exe("/usr/bin/bash")
        .cwd(LEDGERLY);
    next_js(&linux, 3000, 2999, LEDGERLY, 3000);
    linux
        .process(3100, 2002, "bash")
        .args(&["/bin/bash", "-c", "rg todo"])
        .exe("/usr/bin/bash")
        .cwd(LEDGERLY);
    linux.process(3101, 3100, "rg").args(&["rg", "todo"]).exe("/usr/bin/rg").cwd(LEDGERLY).uses(200, 1, 90.0);
    mark(&linux, 2999, 3101, Agent::ClaudeCode);
    linux
}

/// The same server, after Claude Code and its terminal are gone.
pub fn left_by_claude_code() -> FakeLinux {
    let linux = FakeLinux::new();
    next_js(&linux, 3000, 900, LEDGERLY, 3000);
    mark(&linux, 3000, 3004, Agent::ClaudeCode);
    linux
}

pub fn two_servers_under_concurrently() -> FakeLinux {
    let linux = FakeLinux::new();
    let (dir, bin) = ("/home/ali/Dev/shop", "/home/ali/Dev/shop/node_modules/.bin/concurrently");
    terminal(&linux);
    linux.process(3000, 2001, "npm run dev").args(&["npm run dev"]).exe(NODE).cwd(dir);
    script(&linux, 3001, 3000, "concurrently \"npm:api\" \"npm:web\"", dir);
    linux.process(3002, 3001, "node").args(&["node", bin, "npm:api", "npm:web"]).exe(NODE).cwd(dir);
    linux.process(3010, 3002, "npm run api").args(&["npm run api"]).exe(NODE).cwd(dir);
    linux.process(3011, 3010, "node").args(&["node", "server.js"]).exe(NODE).cwd("/home/ali/Dev/shop/api");
    linux.process(3020, 3002, "npm run web").args(&["npm run web"]).exe(NODE).cwd(dir);
    linux.process(3021, 3020, "node").args(&["node", "vite.js"]).exe(NODE).cwd("/home/ali/Dev/shop/web");
    linux.listen(3011, 4000).listen(3021, 5173).listen(3021, 24678);
    linux
}

/// `python3 manage.py runserver` in the terminal inside VS Code, while its debugger waits.
pub fn terminal_in_vs_code() -> FakeLinux {
    let linux = FakeLinux::new();
    let dir = "/home/ali/Dev/payrollx";
    let debugger = "/home/ali/.vscode/extensions/ms-python.debugpy-2025.18.0/bundled/libs/debugpy/adapter";
    linux.process(2000, 900, "code").exe("/usr/share/code/code").uses(300, 100, 1.0);
    linux.process(2010, 2000, "code").args(&["/usr/share/code/code", "--type=utility"]).uses(200, 100, 1.0);
    shell(&linux, 2020, 2010);
    linux
        .process(2021, 2010, "node")
        .args(&["/usr/share/code/code", "/x/tsserver.js"])
        .cwd(dir)
        .uses(900, 40, 1.0);
    linux
        .process(2022, 2010, "python3")
        .args(&["/bin/python3", debugger, "--port", "40123"])
        .exe(PYTHON)
        .cwd(dir);
    linux.process(3000, 2020, "python3").args(&["python3", "manage.py", "runserver"]).exe(PYTHON).cwd(dir);
    linux.process(3001, 3000, "python3").args(&[PYTHON, "manage.py", "runserver"]).exe(PYTHON).cwd(dir);
    linux.listen(2010, 6010).listen(2022, 40123).listen(3001, 8000);
    linux
}

/// Services of the system, seen as the kernel shows them: with their cgroup and without their processes.
pub fn services() -> FakeLinux {
    let linux = FakeLinux::new();
    linux.process(700, 1, "postgres").uid(112).uses(40, 30, 0.0);
    linux.process(701, 1, "docker-proxy").uid(0);
    linux
        .listen_as_service(5432, 112, "/system.slice/system-postgresql.slice/postgresql@16-main.service")
        .listen_as_service(6379, 0, "/system.slice/docker.service")
        .listen_as_service(53, 101, "/system.slice/systemd-resolved.service");
    linux
}

/// Linux Mint with its helpers, a window of Chrome with 30 processes, and an applet that holds a port.
pub fn desktop() -> FakeLinux {
    let linux = FakeLinux::new();
    let applet = "/usr/lib/linuxmint/mintUpdate/mintUpdate.py";
    linux.process(2, 0, "kthreadd").uid(0).uses(0, 0, 0.0);
    linux.process(30, 2, "kworker/0:1").uid(0).uses(0, 0, 1.0);
    linux.process(800, 1, "Xorg").uid(0).uses(150, 60, 4.0);
    linux.process(1000, 900, "cinnamon-sessio").uses(60, 40, 0.0);
    linux.process(1001, 1000, "cinnamon").uses(400, 100, 5.0);
    linux.process(1010, 1000, "csd-power").uses(40, 30, 0.0);
    linux.process(1011, 900, "pipewire").uses(20, 10, 1.0);
    linux.process(1020, 1000, "nm-applet").uses(25, 15, 0.0);
    linux
        .process(1100, 1000, "python3")
        .args(&["/usr/bin/python3", applet])
        .exe(PYTHON)
        .cwd("/home/ali")
        .uses(90, 20, 0.0);
    linux.process(1101, 1001, "chrome").exe("/opt/google/chrome/chrome").uses(300, 200, 2.0);
    for pid in 1102..1131 {
        linux.process(pid, 1101, "chrome").exe("/opt/google/chrome/chrome").uses(150, 100, 1.0);
    }
    linux.process(1200, 1001, "bruno").exe("/opt/Bruno/bruno").uses(250, 50, 0.0);
    linux.process(1201, 1001, "tiny-helper").exe("/usr/bin/tiny-helper").uses(12, 2, 0.0);
    linux.listen(1100, 7777).listen(1101, 9222);
    terminal(&linux);
    linux.process(2002, 2001, "vim").exe("/usr/bin/vim.basic").uses(12, 8, 0.0);
    linux
}

/// Two projects of one repository, each started by hand in a terminal of its own.
pub fn monorepo() -> FakeLinux {
    let linux = FakeLinux::new();
    terminal(&linux);
    shell(&linux, 2002, 2000);
    for (pid, shell, name, port) in [(3000, 2001, "web", 3000), (3100, 2002, "api", 4000)] {
        let dir = format!("/home/ali/Dev/shop/{name}");
        linux.process(pid, shell, "npm run dev").args(&["npm run dev"]).exe(NODE).cwd(&dir);
        linux.process(pid + 1, pid, "node").args(&["node", "server.js"]).exe(NODE).cwd(&dir);
        linux.listen(pid + 1, port);
    }
    linux
}

/// A dev server that opened a browser, an editor and a shell. A browser for tests belongs to it.
pub fn server_that_opens_things() -> FakeLinux {
    let linux = npm_in_a_terminal();
    linux.process(3010, 3003, "chrome").args(&["/opt/google/chrome/chrome", "http://localhost:3000"]);
    linux.process(3011, 3010, "chrome").args(&["/opt/google/chrome/chrome", "--type=renderer"]);
    linux.process(3020, 3003, "code").args(&["/usr/share/code/code", "app/page.tsx"]);
    linux.process(3021, 3020, "node").args(&["node", "/x/eslint.js"]).exe(NODE).cwd(LEDGERLY);
    shell(&linux, 3030, 3003);
    linux.process(3040, 3003, "chrome").args(&["chrome", "--headless=new"]).cwd(LEDGERLY);
    linux
}

/// Ledgerly as Kennel runs it, and a second copy of it in a terminal.
pub fn run_by_kennel() -> FakeLinux {
    let linux = FakeLinux::new();
    linux.process(5000, 900, "npm run dev").args(&["npm run dev"]).exe(NODE).cwd(LEDGERLY);
    linux
        .process(5001, 5000, "node")
        .args(&["node", "server.js"])
        .exe(NODE)
        .cwd(LEDGERLY)
        .age(Duration::from_secs(9));
    linux.state().units.push(Unit {
        project: ProjectId::from_name("Ledgerly"),
        cgroup_id: 77_000,
        frozen: false,
        pids: vec![5000, 5001],
        memory: 300 << 20,
        swapped: 0,
        cpu_usec: 12,
    });
    linux.listen(5001, 3000);
    next_js(&linux, 6000, 900, LEDGERLY, 3001);
    linux
}
