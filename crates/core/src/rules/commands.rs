//! What somebody typed to start a dev server, told from the arguments that the kernel shows.

use std::{
    borrow::Cow,
    path::{Path, PathBuf},
};

use super::{
    look::Look,
    names::{Known, known, lower},
    programs::{ShellUse, file_name, program, script, shell_use, title, tool},
};
use crate::{ProcessDetails, words};

/// Nobody reads more than this, and some Java programs have command lines of many thousand letters.
const LONGEST: usize = 300;

/// The command that starts the process at `top` again from the project folder `dir`.
pub fn typed(look: &Look<'_>, top: usize, dir: &Path) -> String {
    let mut place = top;
    let command = loop {
        let Some(details) = look.details(place) else { break look.at(place).name.to_string() };
        let child = look.tree.children(place).find(|&child| look.is_alive(child));
        match (shell_text(look, place, &details), child) {
            // AI tools wrap a command in a page of preparations. What it started is what counts.
            (Some(text), Some(child)) if !is_single_command(text) => place = child,
            (Some(text), _) => break from_folder(details.cwd.as_deref(), dir, text.to_owned()),
            (None, child) => {
                let command = from_args(&look.at(place).name, &details);
                let package =
                    child.filter(|_| command.starts_with("npm ")).and_then(|child| package(look, child));
                break from_folder(package.as_deref().or(details.cwd.as_deref()), dir, command);
            }
        }
    };
    shorten(&words::one_line(&command), LONGEST)
}

/// The text that a shell runs, if the process is a shell.
fn shell_text<'a>(look: &Look<'_>, place: usize, details: &'a ProcessDetails) -> Option<&'a str> {
    let is_shell = known(program(&look.at(place).name, details)) == Some(Known::Shell);
    match shell_use(&details.args) {
        ShellUse::Command(text) if is_shell => Some(text),
        _ => None,
    }
}

/// The folder of the package whose script npm runs in this shell.
///
/// `npm --prefix web run dev` looks like `npm run dev` from outside, but the script runs in `web`.
fn package(look: &Look<'_>, shell: usize) -> Option<PathBuf> {
    let details = look.details(shell)?;
    shell_text(look, shell, &details).filter(|text| !text.contains("cd "))?;
    details.cwd.clone()
}

/// Text of a certain length. The end is replaced by `…` when it is longer.
pub fn shorten(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        return text.to_owned();
    }
    text.chars().take(most - 1).chain(['…']).collect()
}

fn is_single_command(text: &str) -> bool {
    !text.contains(['&', '|', ';', '<', '>', '(', '`', '\n'])
}

/// A command only works again in the folder it ran in, and that may be one below the project folder.
fn from_folder(cwd: Option<&Path>, dir: &Path, command: String) -> String {
    let below = cwd.and_then(|cwd| cwd.strip_prefix(dir).ok()).and_then(Path::to_str);
    match below {
        Some(below) if !below.is_empty() => format!("cd {} && {command}", quoted(below)),
        _ => command,
    }
}

fn from_args(name: &str, details: &ProcessDetails) -> String {
    if let Some(title) = title(&details.args) {
        return from_title(title);
    }
    let Some((first, rest)) = details.args.split_first() else { return name.to_owned() };
    if details.exe.as_deref().and_then(Path::to_str).is_some_and(|exe| exe.contains("/go-build")) {
        return "go run .".to_owned();
    }
    let here = details.cwd.as_deref().and_then(Path::to_str);
    let runtime = program(name, details);
    let runs = script(&details.args)
        .filter(|script| {
            known(&lower(runtime)) == Some(Known::Runtime) && rest.first().is_some_and(|arg| arg == script)
        })
        .and_then(|script| tool_words(runtime, script, here));
    let (words, rest) = match runs {
        Some(words) => (words, rest.get(1..).unwrap_or_default()),
        None => (vec![program_word(first, here)], rest),
    };
    let args = rest.iter().map(|arg| quoted(below(arg, here).unwrap_or(arg)));
    words.into_iter().chain(args).collect::<Vec<_>>().join(" ")
}

/// npm leaves out the `--` that keeps its own options apart from those of the script, and it calls `npx`
/// by its long name.
fn from_title(title: &str) -> String {
    let Some(rest) = title.strip_prefix("npm ") else { return title.to_owned() };
    if let Some(rest) = rest.strip_prefix("exec ") {
        return format!("npx {rest}");
    }
    match rest.split_once(" -") {
        Some((script, options)) => format!("npm {script} -- -{options}"),
        None => title.to_owned(),
    }
}

/// How people start the tool behind a script, when they don't name the runtime: `npm`, `npx vite` or
/// `./.venv/bin/uvicorn`.
fn tool_words<'a>(runtime: &str, script: &'a str, here: Option<&str>) -> Option<Vec<Cow<'a, str>>> {
    let name = tool(script);
    if matches!(name, "npm" | "npx" | "yarn" | "pnpm" | "pnpx" | "corepack") {
        return Some(vec![name.into()]);
    }
    if !file_folder(script).ends_with("bin") {
        return None;
    }
    if script.contains("/node_modules/") {
        return Some(vec!["npx".into(), quoted(name)]);
    }
    match below(script, here) {
        Some(_) if runtime.starts_with("python") => Some(vec![program_word(script, here)]),
        None if script.starts_with('/') && is_on_the_path(runtime, script) => {
            Some(vec![quoted(file_name(script))])
        }
        None if script.starts_with('/') => Some(vec![quoted(script)]),
        _ => None,
    }
}

/// A virtual environment of Python is a folder with programs that a new shell does not find by name.
fn is_on_the_path(runtime: &str, script: &str) -> bool {
    !runtime.starts_with("python") || script.starts_with("/usr/") || script.contains("/.local/bin/")
}

/// The first word of a command: the program by its name, or by its place if it is part of the project.
fn program_word<'a>(program: &'a str, here: Option<&str>) -> Cow<'a, str> {
    if program.contains("/node_modules/") {
        return format!("npx {}", quoted(tool(program))).into();
    }
    match below(program, here) {
        Some(path) => format!("./{}", quoted(path)).into(),
        None if program.starts_with('/') => quoted(file_name(program)),
        None if program.contains('/') && !program.starts_with('.') => format!("./{}", quoted(program)).into(),
        None => quoted(program.trim_start_matches('-')),
    }
}

/// The path from the folder where it runs, if it lies in there.
fn below<'a>(path: &'a str, here: Option<&str>) -> Option<&'a str> {
    path.strip_prefix(here?)?.strip_prefix('/').filter(|path| !path.is_empty())
}

fn file_folder(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(folder, _)| folder)
}

/// The argument as a shell needs it.
fn quoted(arg: &str) -> Cow<'_, str> {
    let is_plain = |character: char| {
        character.is_alphanumeric()
            || matches!(character, '_' | '-' | '.' | '/' | ':' | '=' | '@' | '%' | '+' | ',')
    };
    if !arg.is_empty() && arg.chars().all(is_plain) {
        Cow::Borrowed(arg)
    } else {
        Cow::Owned(format!("'{}'", arg.replace('\'', r"'\''")))
    }
}
