//! What a process is to the rules, from its name and its command line.

use std::path::Path;

use super::names::{Known, bare, known};
use crate::{Agent, ProcessDetails};

/// What a process is to the rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// A terminal window, or a program that keeps shells alive without one, such as `tmux`.
    Terminal,
    /// A shell that waits for somebody to type.
    Prompt,
    /// A shell that runs one command or a script, and then ends.
    Wrapper,
    /// An editor, with the parts that it starts for itself.
    Editor,
    /// An AI coding tool.
    Agent(Agent),
    /// A browser that somebody looks at.
    Browser,
    /// The desktop itself.
    Desktop,
    /// It keeps servers running that somebody gave it, such as `pm2`.
    Keeper,
    /// It can stand between what somebody typed and the server.
    Helper,
    /// A helper that starts several servers on purpose.
    Starter,
    /// Anything else.
    Other,
}

impl Role {
    /// The role of a program that is always the same, whatever its command line says.
    pub fn of(known: Known) -> Option<Self> {
        match known {
            Known::Terminal => Some(Self::Terminal),
            Known::Editor => Some(Self::Editor),
            Known::Agent(agent) => Some(Self::Agent(agent)),
            Known::Desktop => Some(Self::Desktop),
            Known::Keeper => Some(Self::Keeper),
            Known::Browser | Known::Helper | Known::Starter | Known::Shell | Known::Runtime => None,
        }
    }

    /// Whether it is never part of a dev server, even when a dev server started it.
    pub fn stands_alone(self) -> bool {
        matches!(
            self,
            Self::Terminal
                | Self::Prompt
                | Self::Editor
                | Self::Agent(_)
                | Self::Browser
                | Self::Desktop
                | Self::Keeper
        )
    }
}

/// The role, if the kernel's name for the process is enough to tell.
pub fn role_by_name(name: &str) -> Option<Role> {
    known(name).and_then(Role::of)
}

/// The role of a process with this name from the kernel.
pub fn role(name: &str, details: &ProcessDetails) -> Role {
    if details.exe.as_deref().is_some_and(is_fresh_build) {
        return Role::Other;
    }
    let program = program(name, details);
    if let Some(role) = role_by_name(name).or_else(|| role_by_name(program)) {
        return role;
    }
    match known(program) {
        Some(Known::Starter) => Role::Starter,
        Some(Known::Helper) if program == "make" && runs_in_parallel(&details.args) => Role::Starter,
        Some(Known::Helper) => Role::Helper,
        Some(Known::Shell) => match shell_use(&details.args) {
            ShellUse::Prompt => Role::Prompt,
            ShellUse::Command(_) | ShellUse::Script => Role::Wrapper,
        },
        Some(Known::Runtime) => role_of_runtime(program, details),
        // Tests start browsers of their own, and those have to go together with the tests.
        Some(Known::Browser) if details.args.iter().any(|arg| is_for_machines(arg)) => Role::Other,
        Some(Known::Browser) => Role::Browser,
        _ => Role::Other,
    }
}

fn role_of_runtime(program: &str, details: &ProcessDetails) -> Role {
    let first = details.args.first().map(String::as_str);
    let script = script(&details.args);
    if details.exe.as_deref().and_then(Path::to_str).into_iter().chain(script).any(is_part_of_editor) {
        return Role::Editor;
    }
    for file in first.into_iter().chain(script) {
        if let Some(Known::Agent(agent)) = known(file_name(file)) {
            return Role::Agent(agent);
        }
    }
    if let Some(agent) = details.args.iter().find_map(|arg| agent_package(arg)) {
        return Role::Agent(agent);
    }
    let title = title(&details.args).and_then(|title| title.split(' ').next());
    let runs_scripts = program == "bun" && matches!(script, Some("run" | "x"));
    match title.or(script.map(tool)).and_then(known) {
        Some(Known::Starter) => Role::Starter,
        _ if runs_scripts => Role::Starter,
        _ => Role::Helper,
    }
}

/// Whether somebody built this program from source a moment ago. Its name then says nothing: a crate can
/// be called `studio` too.
fn is_fresh_build(exe: &Path) -> bool {
    let mut parts = exe.iter().filter_map(|part| part.to_str());
    parts.any(|part| part == "target" || part.starts_with("go-build"))
}

/// Editors bring programs that run in a normal runtime, such as debuggers and language servers.
fn is_part_of_editor(path: &str) -> bool {
    [
        "/.vscode/extensions/",
        "/.vscode-",
        "/.cursor/extensions/",
        "/.cursor-server/",
        "/.windsurf/",
        "/jbr/bin/",
    ]
    .iter()
    .any(|folder| path.contains(folder))
}

fn agent_package(arg: &str) -> Option<Agent> {
    [
        ("@anthropic-ai/claude-code", Agent::ClaudeCode),
        ("@openai/codex", Agent::Codex),
        ("@google/gemini-cli", Agent::GeminiCli),
        ("/cursor-agent/", Agent::Cursor),
    ]
    .into_iter()
    .find_map(|(package, agent)| arg.contains(package).then_some(agent))
}

fn runs_in_parallel(args: &[String]) -> bool {
    args.iter().any(|arg| arg.starts_with("--jobs") || arg.starts_with("-j"))
}

fn is_for_machines(arg: &str) -> bool {
    arg.starts_with("--headless") || arg == "-headless" || arg.starts_with("--remote-debugging-p")
}

/// The file name of the program: from the file itself, else from the first argument, else the kernel's
/// name.
pub fn program<'a>(name: &'a str, details: &'a ProcessDetails) -> &'a str {
    let exe = details.exe.as_deref().and_then(Path::file_name).and_then(|file| file.to_str());
    let first = || details.args.first().map(|arg| file_name(arg.split(' ').next().unwrap_or_default()));
    exe.or_else(first)
        .map(|name| name.trim_start_matches('-'))
        .filter(|name| !name.is_empty())
        .unwrap_or(name)
}

/// The title that a program wrote over its command line, such as `next-server (v15.1.0)`.
pub fn title(args: &[String]) -> Option<&str> {
    let [title] = args else { return None };
    // A path can have spaces too.
    title.split_once(' ').filter(|(word, _)| !word.contains('/')).map(|_| title.as_str())
}

/// What a runtime runs: `manage.py` for `python3 -u manage.py runserver`, `uvicorn` for `python3 -m uvicorn`.
pub fn script(args: &[String]) -> Option<&str> {
    let mut rest = args.iter().skip(1).map(String::as_str).peekable();
    while let Some(arg) = rest.next() {
        match arg {
            "-m" | "-jar" => return rest.next(),
            "-c" | "-e" | "--eval" | "-p" | "--print" => return None,
            "-r"
            | "--require"
            | "--import"
            | "--loader"
            | "--experimental-loader"
            | "-C"
            | "--conditions"
            | "-W"
            | "-X"
            | "-d"
            | "-S"
            | "-t"
            | "-cp"
            | "-classpath"
            | "--class-path" => {
                rest.next();
            }
            // A folder for Ruby and Perl, and for Python a word of its own.
            "-I" => {
                rest.next_if(|next| !next.starts_with('-'));
            }
            _ if arg.starts_with('-') => {}
            _ => return Some(arg),
        }
    }
    None
}

/// The tool behind a script: `vite` for `node_modules/vite/bin/vite.js`, `yarn` for
/// `.yarn/releases/yarn-4.1.0.cjs`, `npm` for `npm-cli.js`.
pub fn tool(script: &str) -> &str {
    let file = file_name(script);
    let stem = [".js", ".cjs", ".mjs", ".py"].iter().find_map(|end| file.strip_suffix(end)).unwrap_or(file);
    match bare(stem) {
        "npm-cli" => "npm",
        "npx-cli" => "npx",
        "yarnpkg" => "yarn",
        name => name,
    }
}

pub fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// What a shell is there for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellUse<'a> {
    /// It waits for somebody to type.
    Prompt,
    /// It runs this text.
    Command(&'a str),
    /// It runs a file.
    Script,
}

/// Read the options of a shell. In `bash -lc 'npm run dev'` the options hide in one word, and in
/// `bash -o pipefail -c …` one of them has a value of its own.
pub fn shell_use(args: &[String]) -> ShellUse<'_> {
    let mut rest = args.iter().skip(1).map(String::as_str);
    let mut has_command = false;
    while let Some(arg) = rest.next() {
        if let Some(long) = arg.strip_prefix("--") {
            match long {
                "command" => has_command = true,
                "rcfile" | "init-file" | "init-command" => _ = rest.next(),
                _ => {}
            }
        } else if let Some(short) = arg.strip_prefix(['-', '+']).filter(|short| !short.is_empty()) {
            has_command |= short.contains('c');
            if short.ends_with(['o', 'O']) {
                rest.next();
            }
        } else {
            return if has_command { ShellUse::Command(arg) } else { ShellUse::Script };
        }
    }
    ShellUse::Prompt
}
