//! The name of an app, by its topmost process.

use std::path::Path;

use super::{
    commands::shorten,
    look::Look,
    names::{self, Known, bare, known, lower},
    programs::{Role, program, script, tool},
};
use crate::{Agent, ProcessDetails, words};

/// Folders that say nothing about what is in them.
const COMMON_FOLDERS: [&str; 26] = [
    "app",
    "app.asar",
    "bin",
    "build",
    "current",
    "dist",
    "dist-packages",
    "home",
    "jre",
    "lib",
    "lib64",
    "libexec",
    "local",
    "main",
    "node_modules",
    "opt",
    "out",
    "resources",
    "scripts",
    "share",
    "site-packages",
    "src",
    "tmp",
    "usr",
    "var",
    "versions",
];

/// The name that people know the app by, if the kernel's name of the process is enough to tell.
pub fn known_name(look: &Look<'_>, top: usize) -> Option<&'static str> {
    let starter = look.tree.parent(top).map_or("", |parent| &look.at(parent).name);
    match look.quick_role(top) {
        // Whatever runs in a container belongs to Docker, also when it runs as the same user.
        _ if starter.starts_with("containerd-shim") => Some("Docker"),
        Role::Terminal | Role::Prompt => Some("Terminal"),
        Role::Agent(Agent::ClaudeCode) => Some("Claude Code"),
        Role::Agent(Agent::Codex) => Some("Codex"),
        Role::Agent(Agent::Cursor) => Some("Cursor"),
        Role::Agent(Agent::GeminiCli) => Some("Gemini CLI"),
        _ => names::app(bare(&lower(&look.at(top).name))),
    }
}

/// A name for the app with this topmost process.
pub fn app_name(look: &Look<'_>, top: usize) -> String {
    let mut place = top;
    let name = loop {
        if let Some(name) = known_name(look, place) {
            break name.to_owned();
        }
        let Some(details) = look.details(place) else { break capital(bare(&look.at(place).name)) };
        // A shell or a sandbox around an app is not what people started.
        let is_wrapper = look.role(place) == Role::Wrapper || &*look.at(place).name == "bwrap";
        if let Some(child) = look.tree.children(place).find(|&child| look.is_alive(child) && is_wrapper) {
            place = child;
            continue;
        }
        break name_from_files(look, place, &details);
    };
    let name = words::one_line(&name);
    if name.is_empty() { "A program without a name".to_owned() } else { shorten(&name, 60) }
}

fn name_from_files(look: &Look<'_>, place: usize, details: &ProcessDetails) -> String {
    let mut program = program(&look.at(place).name, details);
    // Some programs are files named after their version: `~/.local/share/claude/versions/2.1.358`.
    if !program.contains(char::is_alphabetic)
        && let Some(folder) = details.exe.as_deref().and_then(Path::parent)
        && let Some(name) = telling_name(folder, look.facts.home)
    {
        program = name;
    }
    let lower_program = lower(program);
    let short = bare(&lower_program);
    let known_service = || names::service(short).or_else(|| names::service(&lower_program));
    if let Some(name) = names::app(short).or_else(|| editor_by_path(details)).or_else(known_service) {
        return name.to_owned();
    }
    let runs_scripts = known(&lower_program) == Some(Known::Runtime) || short == "electron";
    if (runs_scripts || matches!(look.role(place), Role::Helper | Role::Starter))
        && let Some(root) = look.project_folder(place)
    {
        return look.facts.folders.name_of(&root);
    }
    if !runs_scripts {
        return capital(bare(program));
    }
    // A script that gave itself a name, such as `mintUpdate`.
    if let [name] = &details.args[..]
        && !name.contains(['/', ' '])
        && known(&lower(name)).is_none()
        && bare(&lower(name)) != short
    {
        return capital(name);
    }
    let home = &look.facts.home;
    let script = script(&details.args).map(|script| {
        let path = details.cwd.as_deref().unwrap_or(Path::new("/")).join(script);
        let is_place = script.contains('/') || script == ".";
        // A program that is called by its name, such as `/usr/bin/blueman-applet`, needs no folder.
        let start = if path.extension().is_some() { path.parent() } else { Some(path.as_path()) };
        let place = start.filter(|_| is_place).and_then(|start| telling_name(start, home));
        capital(place.unwrap_or_else(|| last_name(program, tool(script))))
    });
    let above_electron = || {
        let folder = details.exe.as_deref().filter(|_| short == "electron")?.parent()?;
        telling_name(folder, home).map(|folder| capital(bare(folder)))
    };
    script.or_else(above_electron).unwrap_or_else(|| capital(bare(program)))
}

/// The nearest name in a path that says something: `Bruno` in `/opt/Bruno/resources`.
fn telling_name<'a>(path: &'a Path, home: &Path) -> Option<&'a str> {
    path.ancestors()
        .take_while(|path| *path != home)
        .filter_map(|path| path.file_name()?.to_str())
        .find(|name| !COMMON_FOLDERS.contains(name) && !name.starts_with('.'))
}

/// Java starts classes by their long name: `GradleDaemon` in `org.gradle.launcher.GradleDaemon`.
fn last_name<'a>(program: &str, name: &'a str) -> &'a str {
    if program == "java" { name.rsplit('.').next().unwrap_or(name) } else { name }
}

/// Some editors run in a `java` that they bring along, so only its folder tells them apart. Parts of
/// others run in `node` or `python3`.
fn editor_by_path(details: &ProcessDetails) -> Option<&'static str> {
    let exe = details.exe.as_deref().and_then(Path::to_str);
    let paths = || exe.into_iter().chain(script(&details.args));
    if paths().any(|path| path.contains("/.vscode")) {
        return Some("VS Code");
    }
    exe.filter(|exe| exe.contains("/jbr/bin/"))?.split('/').rev().find_map(|folder| {
        let folder = folder.to_ascii_lowercase();
        [
            "pycharm",
            "webstorm",
            "phpstorm",
            "goland",
            "clion",
            "rider",
            "rubymine",
            "rustrover",
            "datagrip",
            "studio",
            "idea",
            "intellij",
        ]
        .iter()
        .find(|name| folder.contains(**name))
        .and_then(|name| names::app(if *name == "intellij" { "idea" } else { name }))
    })
}

fn capital(name: &str) -> String {
    let mut letters = name.chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}
