//! Taking a command apart, down to the programs behind the scripts it runs.

use std::path::{Path, PathBuf};

use super::scripts;

/// How many scripts in a row are followed: `npm run dev` may run `npm run web`, and so on.
const DEEPEST: u8 = 3;
/// Scripts can multiply by calling each other, so looking ends after this many programs.
const MOST_STEPS: usize = 40;

/// One program that a command runs.
pub(super) struct Step {
    /// The program and its arguments, without quotes.
    pub words: Vec<String>,
    /// The folder it runs in.
    pub dir: PathBuf,
    /// It only runs a script, and the programs of that script are the next steps.
    pub runs_script: bool,
}

/// Every program that a command runs, with those behind the scripts in `package.json`.
pub(super) fn steps(command: &str, dir: &Path) -> Vec<Step> {
    let mut steps = Vec::new();
    collect(command, dir, DEEPEST, &mut steps);
    steps
}

fn collect(command: &str, dir: &Path, deeper: u8, steps: &mut Vec<Step>) {
    let mut dir = dir.to_owned();
    for call in calls(command) {
        if steps.len() >= MOST_STEPS {
            return;
        }
        if let [first, folder, ..] = call.as_slice()
            && first == "cd"
        {
            dir.push(folder);
            continue;
        }
        // Commands in quotes, such as `concurrently "npm run api" "npm run web"`.
        let (inner, words): (Vec<_>, Vec<_>) =
            call.into_iter().partition(|word| word.contains(char::is_whitespace));
        let scripts = if deeper > 0 { scripts_behind(&words, &dir) } else { Vec::new() };
        steps.push(Step { words, dir: dir.clone(), runs_script: !scripts.is_empty() });
        for command in inner {
            collect(&command, &dir, deeper, steps);
        }
        for (command, dir) in scripts {
            collect(&command, &dir, deeper - 1, steps);
        }
    }
}

/// The program calls in a command line, as words without quotes.
fn calls(command: &str) -> Vec<Vec<String>> {
    let mut calls = vec![Vec::new()];
    let mut word = String::new();
    let mut quote = None;
    // The space at the end finishes the last word.
    for character in command.chars().chain([' ']) {
        match quote {
            Some(open) if open == character => quote = None,
            None if matches!(character, '"' | '\'') => quote = Some(character),
            None if character.is_whitespace() || matches!(character, '&' | '|' | ';' | '(' | ')') => {
                if !word.is_empty()
                    && let Some(call) = calls.last_mut()
                {
                    call.push(std::mem::take(&mut word));
                }
                if !character.is_whitespace() {
                    calls.push(Vec::new());
                }
            }
            _ => word.push(character),
        }
    }
    calls.retain(|call| !call.is_empty());
    calls
}

/// The commands of the scripts that a call runs, and the folder they run in.
fn scripts_behind(words: &[String], dir: &Path) -> Vec<(String, PathBuf)> {
    let is_manager = |word: &str| matches!(word, "npm" | "pnpm" | "yarn" | "bun");
    let mut folder = dir.to_owned();
    // `concurrently npm:api npm:web`
    let mut names: Vec<&str> = words
        .iter()
        .filter_map(|word| word.split_once(':').filter(|(manager, _)| is_manager(manager)))
        .map(|(_, name)| name)
        .collect();
    let mut rest = words.iter().map(String::as_str);
    let runner =
        rest.find(|word| is_manager(word) || matches!(*word, "npm-run-all" | "run-s" | "run-p" | "deno"));
    match runner {
        Some("npm-run-all" | "run-s" | "run-p") => names.extend(rest.filter(|word| !word.starts_with('-'))),
        Some(_) => {
            while let Some(word) = rest.next() {
                match word {
                    "--" => break,
                    "--prefix" | "--cwd" | "--dir" | "-C" => folder.extend(rest.next()),
                    "run" | "run-script" | "task" => {}
                    name if names.is_empty() && !name.starts_with('-') => names.push(name),
                    _ => {}
                }
            }
        }
        None if names.is_empty() => return Vec::new(),
        None => {}
    }
    let known = if runner == Some("deno") { scripts::of_deno(&folder) } else { scripts::of_package(&folder) };
    let fits = |name: &str, key: &str| match name.split_once('*') {
        Some((start, _)) => key.starts_with(start),
        None => key == name,
    };
    let wanted = names.iter().flat_map(|name| known.iter().filter(|(key, _)| fits(name, key)));
    wanted.map(|(_, command)| (command.clone(), folder.clone())).collect()
}
