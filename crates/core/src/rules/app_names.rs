//! The name of an app, by its topmost process.

use std::path::{Component, Path};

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
    match look.quick_role(top) {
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
    let program = program(&look.at(place).name, details);
    let lower_program = lower(program);
    let short = bare(&lower_program);
    if let Some(name) = names::app(short).or_else(|| editor_by_path(details)) {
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
    let script = script(&details.args);
    let from_script = script.and_then(|script| {
        let path = details.cwd.as_deref().unwrap_or(Path::new("/")).join(script);
        let in_folder =
            || own_folder(&path, &look.facts.home).filter(|_| script.contains('/') || script == ".");
        in_folder().or_else(|| Some(last_name(program, tool(script)))).map(capital)
    });
    let from_program = || {
        details
            .exe
            .as_deref()
            .filter(|_| short == "electron")
            .and_then(|exe| own_folder(exe, &look.facts.home).map(|folder| capital(bare(folder))))
    };
    from_script.or_else(from_program).unwrap_or_else(|| capital(bare(program)))
}

/// The nearest folder above a file whose name says something: `Bruno` for `/opt/Bruno/resources/app.asar`.
fn own_folder<'a>(file: &'a Path, home: &Path) -> Option<&'a str> {
    let is_folder = file.extension().is_none();
    let mut path = Some(file).filter(|_| is_folder).or(file.parent())?;
    loop {
        if path == home {
            return None;
        }
        match path.components().next_back()? {
            Component::Normal(name) => {
                let name = name.to_str()?;
                if !COMMON_FOLDERS.contains(&name) && !name.starts_with('.') {
                    return Some(name);
                }
            }
            Component::RootDir | Component::Prefix(_) => return None,
            Component::CurDir | Component::ParentDir => {}
        }
        path = path.parent()?;
    }
}

/// Java starts classes by their long name: `GradleDaemon` in `org.gradle.launcher.GradleDaemon`.
fn last_name<'a>(program: &str, name: &'a str) -> &'a str {
    if program == "java" { name.rsplit('.').next().unwrap_or(name) } else { name }
}

/// The editors of JetBrains all run in `java`, so only the folder tells them apart. Parts of VS Code
/// and its relatives run in `node` or `python3`.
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
