//! Ports in the settings files of a project.

use std::path::Path;

use serde_json::Value;

use super::files;
use crate::Port;

/// `PORT=` in the first environment file that has it.
///
/// These files hold secrets, so nothing but this one line is ever kept.
pub(super) fn environment_port(dir: &Path) -> Option<Port> {
    [".env.local", ".env.development", ".env"]
        .iter()
        .find_map(|name| files::pick_line(&dir.join(name), port_line))
}

fn port_line(line: &str) -> Option<Port> {
    let line = line.trim_start();
    let line = line.strip_prefix("export ").unwrap_or(line).trim_start();
    let value = line.strip_prefix("PORT")?.trim_start().strip_prefix('=')?.trim_start();
    let value = value.trim_start_matches(['"', '\'']);
    value.split(|end: char| end.is_whitespace() || matches!(end, '"' | '\'' | '#')).next()?.parse().ok()
}

/// `port` in one part of a settings file in JavaScript, such as `server` in `vite.config.ts`.
///
/// Only a plain number counts, because Kennel does not run the file.
pub(super) fn script_port(dir: &Path, file: &str, part: &str) -> Option<Port> {
    let endings = ["ts", "js", "mjs", "mts", "cjs", "cts"];
    let text = endings.iter().find_map(|ending| files::text(&dir.join(format!("{file}.{ending}"))))?;
    port_in_part(&files::without_comments(&text), part)
}

fn port_in_part(text: &str, part: &str) -> Option<Port> {
    let mut parts =
        text.match_indices(part).filter_map(|(at, _)| value_of(text, at, part)?.strip_prefix('{'));
    let part = parts.next()?;
    let mut depth = 0_usize;
    for (at, character) in part.char_indices() {
        match character {
            '{' | '[' | '(' => depth += 1,
            '}' | ']' | ')' => depth = depth.checked_sub(1)?,
            'p' if depth == 0 => {
                if let Some(value) = value_of(part, at, "port") {
                    let end = value.find([',', '}', '\n'])?;
                    return value.get(..end)?.parse().ok();
                }
            }
            _ => {}
        }
    }
    None
}

/// What stands behind `name:` at this place, unless it is only the end of a longer name.
fn value_of<'a>(text: &'a str, at: usize, name: &str) -> Option<&'a str> {
    let (before, from) = text.split_at_checked(at)?;
    let is_whole = !before.ends_with(|character: char| character.is_alphanumeric() || character == '_');
    let behind = from.strip_prefix(name)?.trim_start_matches(['"', '\'']).trim_start();
    is_whole.then_some(behind.strip_prefix(':')?.trim_start())
}

/// The port of the first app in `angular.json` that chose one.
pub(super) fn angular_port(dir: &Path) -> Option<Port> {
    let settings = files::json(&dir.join("angular.json"))?;
    let port = settings.get("projects")?.as_object()?.values().find_map(|app| {
        let tasks = app.get("architect").or_else(|| app.get("targets"))?;
        tasks.pointer("/serve/options/port").and_then(Value::as_u64)
    })?;
    u16::try_from(port).ok()?.try_into().ok()
}
