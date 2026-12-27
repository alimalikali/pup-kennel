use std::{env, path::Path};

use serde_json::Value;

use super::{Suggestion, compose, files, port_of, project_name, scripts, steps::steps, tools};
use crate::Draft;

/// Scripts that start a project, best first.
const SCRIPTS: [&str; 7] = ["dev", "develop", "start:dev", "dev:server", "start", "serve", "preview"];
/// How many of them are only for work on the project. The others may need a build first.
const FOR_WORK: usize = 4;

/// Look at a folder that somebody wants to add.
///
/// It reads a few small files and never runs anything.
pub fn suggest(dir: &Path) -> Suggestion {
    let mut commands = commands(dir).into_iter();
    let command = commands.next().unwrap_or_default();
    let draft = Draft {
        name: project_name(dir),
        dir: dir.to_owned(),
        port: port_of(&command, dir),
        command,
        auto_sleep_minutes: None,
    };
    Suggestion { draft, other_commands: commands.collect() }
}

/// Every command that may start the project, best first.
fn commands(dir: &Path) -> Vec<String> {
    let (scripts, one_is_for_work) = package_scripts(dir);
    let mut commands = Vec::new();
    // These frameworks also have a `package.json`, but its scripts only build their styles.
    commands.extend(django(dir));
    commands.extend(fixed(dir, &[("artisan", "php artisan serve"), ("bin/rails", "bin/rails server")]));
    if commands.is_empty() {
        commands.extend(fixed(dir, &[("config.ru", "bundle exec rackup")]));
    }
    commands.extend(phoenix(dir));
    commands.extend(scripts);
    commands.extend(deno(dir));
    commands.extend(python_app(dir));
    commands.extend(cargo(dir));
    commands.extend(go(dir));
    commands.extend(fixed(dir, &[("hugo.toml", "hugo server"), ("_config.yml", "bundle exec jekyll serve")]));
    commands.extend(make(dir));
    if compose::NAMES.iter().any(|name| dir.join(name).is_file()) {
        let place = if one_is_for_work { commands.len() } else { 0 };
        commands.insert(place, "docker compose up".to_owned());
    }
    commands
}

/// Commands that only depend on whether a file is there.
fn fixed(dir: &Path, list: &[(&str, &str)]) -> Vec<String> {
    list.iter()
        .filter(|(file, _)| dir.join(file).is_file())
        .map(|(_, command)| (*command).to_owned())
        .collect()
}

/// The commands for the scripts in `package.json`, and whether one of them is made for working on the
/// project.
fn package_scripts(dir: &Path) -> (Vec<String>, bool) {
    let scripts = scripts::of_package(dir);
    if scripts.is_empty() {
        return (Vec::new(), false);
    }
    let is_dev_server = |command: &str| {
        steps(command, dir).iter().any(|step| !step.runs_script && tools::find(&step.words).is_some())
    };
    let manager = package_manager(dir);
    let mut one_is_for_work = false;
    let mut commands = Vec::new();
    for (place, name) in SCRIPTS.iter().enumerate() {
        if let Some((_, command)) = scripts.iter().find(|(key, _)| key == name) {
            one_is_for_work |= place < FOR_WORK || is_dev_server(command);
            // `pnpm dev` and `yarn dev` are what people type.
            let run = if matches!(manager, "pnpm" | "yarn") { "" } else { "run " };
            commands.push(format!("{manager} {run}{name}"));
        }
    }
    for (name, command) in &scripts {
        if !SCRIPTS.contains(&name.as_str()) && needs_no_quotes(name) && is_dev_server(command) {
            // With `run`, because a name such as `server` can be a command of the package manager itself.
            commands.push(format!("{manager} run {name}"));
        }
    }
    (commands, one_is_for_work)
}

/// Whether a shell takes the name as it is. Names in `package.json` can hold anything.
fn needs_no_quotes(name: &str) -> bool {
    !name.starts_with('-')
        && name.chars().all(|letter| letter.is_ascii_alphanumeric() || ":._-/@+".contains(letter))
}

/// The package manager of the project. In a bigger project its files are further up.
fn package_manager(dir: &Path) -> &'static str {
    let home = env::home_dir();
    for folder in dir.ancestors().take_while(|folder| Some(*folder) != home.as_deref()) {
        if let Some(manager) = written_manager(folder).or_else(|| locked_manager(folder)) {
            return manager;
        }
        if folder.join(".git").exists() {
            break;
        }
    }
    "npm"
}

/// `"packageManager": "pnpm@10.1.0"`
fn written_manager(dir: &Path) -> Option<&'static str> {
    let package = files::json(&dir.join("package.json"))?;
    let written = package.get("packageManager").and_then(Value::as_str)?.split('@').next()?;
    ["npm", "pnpm", "yarn", "bun"].into_iter().find(|manager| *manager == written)
}

fn locked_manager(dir: &Path) -> Option<&'static str> {
    [
        ("pnpm-lock.yaml", "pnpm"),
        ("yarn.lock", "yarn"),
        ("bun.lock", "bun"),
        ("bun.lockb", "bun"),
        ("package-lock.json", "npm"),
    ]
    .into_iter()
    .find(|(file, _)| dir.join(file).is_file())
    .map(|(_, manager)| manager)
}

fn deno(dir: &Path) -> Option<String> {
    let tasks = scripts::of_deno(dir);
    let name = SCRIPTS.iter().find(|name| tasks.iter().any(|(key, _)| key == *name))?;
    Some(format!("deno task {name}"))
}

/// The project's own Python, or `python3`: Debian, Ubuntu and Mint have no `python`.
fn python(dir: &Path) -> &'static str {
    let own = [".venv/bin/python", "venv/bin/python"].into_iter().find(|path| dir.join(path).is_file());
    own.unwrap_or("python3")
}

fn django(dir: &Path) -> Option<String> {
    dir.join("manage.py").is_file().then(|| format!("{} manage.py runserver", python(dir)))
}

/// `FastAPI` or Flask, with the app in `main.py` or `app.py`.
fn python_app(dir: &Path) -> Option<String> {
    let module = ["main", "app"].into_iter().find(|name| dir.join(format!("{name}.py")).is_file())?;
    let needs = python_needs(dir);
    let has = |wanted: &str| needs.iter().any(|need| package_name(need).eq_ignore_ascii_case(wanted));
    if has("fastapi") {
        Some(format!("{} -m uvicorn {module}:app --reload", python(dir)))
    } else if has("flask") {
        Some(format!("{} -m flask --app {module} run --debug", python(dir)))
    } else {
        None
    }
}

/// The packages that a Python project needs, such as `fastapi[standard]>=0.1`.
fn python_needs(dir: &Path) -> Vec<String> {
    let requirements = files::text(&dir.join("requirements.txt")).unwrap_or_default();
    let mut needs: Vec<String> = requirements.lines().map(str::to_owned).collect();
    if let Some(project) = files::toml(&dir.join("pyproject.toml")) {
        let list = project.get("project").and_then(|table| table.get("dependencies")?.as_array());
        needs.extend(list.into_iter().flatten().filter_map(|need| need.as_str().map(str::to_owned)));
        let poetry = project.get("tool").and_then(|tool| tool.get("poetry")?.get("dependencies")?.as_table());
        needs.extend(poetry.into_iter().flat_map(|table| table.keys().cloned()));
    }
    needs
}

fn package_name(need: &str) -> &str {
    let need = need.trim_start();
    let is_name = |letter: char| letter.is_ascii_alphanumeric() || "-_.".contains(letter);
    need.split(|letter| !is_name(letter)).next().unwrap_or(need)
}

fn phoenix(dir: &Path) -> Option<String> {
    files::text(&dir.join("mix.exs"))?.contains(":phoenix").then(|| "mix phx.server".to_owned())
}

fn cargo(dir: &Path) -> Option<String> {
    let manifest = files::toml(&dir.join("Cargo.toml"))?;
    let has_program = manifest.contains_key("bin") || dir.join("src/main.rs").is_file();
    (manifest.contains_key("package") && has_program).then(|| "cargo run".to_owned())
}

fn go(dir: &Path) -> Option<String> {
    (dir.join("go.mod").is_file() && dir.join("main.go").is_file()).then(|| "go run .".to_owned())
}

fn make(dir: &Path) -> Option<String> {
    let makefile = files::text(&dir.join("Makefile"))?;
    let has = |target: &str| {
        let mut rules =
            makefile.lines().filter_map(|line| line.strip_prefix(target)?.trim_start().strip_prefix(':'));
        rules.any(|behind| !behind.starts_with('='))
    };
    ["dev", "run"].into_iter().find(|target| has(target)).map(|target| format!("make {target}"))
}
