use std::{env, path::Path};

use serde_json::Value;

use super::files;
use crate::{Draft, words};

/// Names that a generator or a lazy moment left behind. They say nothing about the project.
const GENERATED: [&str; 18] = [
    "my-app",
    "vite-project",
    "nextjs",
    "app",
    "frontend",
    "web",
    "client",
    "server",
    "api",
    "backend",
    "my-v0-project",
    "template",
    "starter",
    // What Lovable, Bolt, Replit, Firebase Studio and Nuxt write.
    "vite_react_shadcn_ts",
    "vite-react-typescript-starter",
    "rest-express",
    "nextn",
    "nuxt-app",
];

/// Folders that are only a part of a project, so their name needs the project's name before it.
const PARTS: [&str; 13] = [
    "app", "apps", "web", "frontend", "client", "server", "api", "backend", "www", "site", "src", "packages",
    "services",
];

/// A name for the project in this folder: the one in `package.json`, `Cargo.toml` or
/// `pyproject.toml`, or else the folder's own name.
pub fn project_name(dir: &Path) -> String {
    let name = written_name(dir).unwrap_or_else(|| folder_name(dir));
    let short: String = name.chars().take(Draft::MAX_NAME).collect();
    short.trim_end().to_owned()
}

fn written_name(dir: &Path) -> Option<String> {
    let in_package_json = || {
        let name = files::json(&dir.join("package.json"))?.get("name").and_then(Value::as_str)?.to_owned();
        // `@company/name`
        name.rsplit('/').next().map(str::to_owned)
    };
    let in_toml = |file: &str, table: &str| {
        let name = files::toml(&dir.join(file))?.get(table)?.get("name")?.as_str()?.to_owned();
        Some(name)
    };
    let says_something = |name: String| {
        let name = words::one_line(&name);
        (!name.is_empty() && !GENERATED.contains(&name.to_lowercase().as_str())).then_some(name)
    };
    in_package_json()
        .and_then(says_something)
        .or_else(|| in_toml("Cargo.toml", "package").and_then(says_something))
        .or_else(|| in_toml("pyproject.toml", "project").and_then(says_something))
}

/// The folder's name, with the project's name before it if it is only a part: `ledgerly server`.
fn folder_name(dir: &Path) -> String {
    let home = env::home_dir();
    let mut names = dir
        .ancestors()
        .take_while(|folder| Some(*folder) != home.as_deref())
        .filter_map(|folder| Some(words::one_line(&folder.file_name()?.to_string_lossy())))
        .filter(|name| !name.is_empty());
    let is_part = |name: &String| PARTS.contains(&name.to_lowercase().as_str());
    match names.next() {
        Some(own) if is_part(&own) => match names.find(|name| !is_part(name)) {
            Some(project) => format!("{project} {own}"),
            None => own,
        },
        Some(own) => own,
        None => "project".to_owned(),
    }
}
