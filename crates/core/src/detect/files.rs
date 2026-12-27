//! Reading the small files that describe a project.

use std::{
    fs::{self, File},
    io::{BufRead, BufReader, Read},
    path::Path,
};

/// Most bytes of a file that are looked at. Files that people write by hand are far smaller.
const LIMIT: u64 = 256 * 1024;

/// The text of a small file. `None` when it is missing, too big, or can't be read.
pub(super) fn text(path: &Path) -> Option<String> {
    let mut bytes = Vec::new();
    open(path)?.read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    Some(text.strip_prefix('\u{feff}').unwrap_or(&text).to_owned())
}

/// The first line of a small file that `pick` has an answer for. The other lines are not kept.
pub(super) fn pick_line<T>(path: &Path, pick: impl Fn(&str) -> Option<T>) -> Option<T> {
    BufReader::new(open(path)?).lines().map_while(Result::ok).find_map(|line| pick(&line))
}

/// The value in a small JSON file. Comments in it are allowed.
pub(super) fn json(path: &Path) -> Option<serde_json::Value> {
    let text = text(path)?;
    serde_json::from_str(&text).or_else(|_| serde_json::from_str(&without_comments(&text))).ok()
}

/// The table in a small TOML file.
pub(super) fn toml(path: &Path) -> Option<toml::Table> {
    text(path)?.parse().ok()
}

fn open(path: &Path) -> Option<impl Read> {
    // Asked before opening, because opening a pipe waits until somebody writes into it.
    let metadata = fs::metadata(path).ok()?;
    (metadata.is_file() && metadata.len() <= LIMIT).then_some(())?;
    Some(File::open(path).ok()?.take(LIMIT))
}

/// JavaScript or JSON without its comments.
pub(super) fn without_comments(text: &str) -> String {
    let mut clean = String::with_capacity(text.len());
    let mut rest = text.chars().peekable();
    let mut quote = None;
    while let Some(character) = rest.next() {
        match (quote, character, rest.peek()) {
            (Some(_), '\\', _) => {
                clean.push(character);
                clean.extend(rest.next());
                continue;
            }
            (Some(open), _, _) if character == open => quote = None,
            (None, '"' | '\'' | '`', _) => quote = Some(character),
            (None, '/', Some('/')) => {
                rest.by_ref().find(|character| *character == '\n');
                clean.push('\n');
                continue;
            }
            (None, '/', Some('*')) => {
                rest.next();
                let mut previous = ' ';
                rest.by_ref().find(|character| {
                    std::mem::replace(&mut previous, *character) == '*' && *character == '/'
                });
                clean.push(' ');
                continue;
            }
            _ => {}
        }
        clean.push(character);
    }
    clean
}
