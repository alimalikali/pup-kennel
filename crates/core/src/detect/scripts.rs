//! The named commands in `package.json` and `deno.json`.

use std::path::Path;

use serde_json::Value;

use super::files;

/// The scripts in `package.json`, as name and command.
pub(super) fn of_package(dir: &Path) -> Vec<(String, String)> {
    files::json(&dir.join("package.json")).map(|package| named(&package, "scripts")).unwrap_or_default()
}

/// The tasks in `deno.json` or `deno.jsonc`, as name and command.
pub(super) fn of_deno(dir: &Path) -> Vec<(String, String)> {
    let settings = files::json(&dir.join("deno.json")).or_else(|| files::json(&dir.join("deno.jsonc")));
    settings.map(|settings| named(&settings, "tasks")).unwrap_or_default()
}

fn named(file: &Value, table: &str) -> Vec<(String, String)> {
    let entries = file.get(table).and_then(Value::as_object).into_iter().flatten();
    entries
        .filter_map(|(name, entry)| {
            // A task of Deno may also be `{"command": "deno run main.ts"}`.
            let command = entry.as_str().or_else(|| entry.get("command")?.as_str())?;
            Some((name.clone(), command.to_owned()))
        })
        .collect()
}
