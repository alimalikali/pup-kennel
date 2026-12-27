//! Ports in compose files.

use std::{net::Ipv4Addr, path::Path};

use super::files;
use crate::Port;

/// The names of compose files, in the order in which Docker looks for them.
pub(super) const NAMES: [&str; 4] =
    ["compose.yaml", "compose.yml", "docker-compose.yml", "docker-compose.yaml"];

/// What databases and queues listen on inside their container. Nobody opens them in a browser.
const HELPERS: [u16; 8] = [1433, 3306, 5432, 5672, 6379, 9092, 11211, 27017];

/// A port of the laptop that leads into a container.
#[derive(Clone, Copy)]
struct Opening {
    outside: Port,
    inside: Option<Port>,
}

/// The port that `docker compose up` opens on the laptop: the first one that is no database, or else
/// the first one.
pub(super) fn port(words: &[String], dir: &Path) -> Option<Port> {
    let named = words.iter().skip_while(|word| !matches!(word.as_str(), "-f" | "--file")).nth(1);
    let text = match named {
        Some(file) => files::text(&dir.join(file)),
        None => NAMES.iter().find_map(|name| files::text(&dir.join(name))),
    }?;
    let openings = openings(&text);
    let is_helper = |opening: &&Opening| opening.inside.is_some_and(|port| HELPERS.contains(&port.get()));
    openings.iter().find(|opening| !is_helper(opening)).or(openings.first()).map(|opening| opening.outside)
}

/// Everything in the `ports:` lists of the file.
///
/// Reading it line by line is enough: people write these lists in only a few ways.
fn openings(text: &str) -> Vec<Opening> {
    let mut openings = Vec::new();
    let mut list = None;
    for line in text.lines() {
        let line = line.split(" #").next().unwrap_or(line).trim_end();
        let content = line.trim_start();
        let indent = line.len() - content.len();
        if content.is_empty() || content.starts_with('#') {
            continue;
        }
        if list.is_some_and(|start| indent > start || (indent == start && content.starts_with('-'))) {
            openings.extend(opening(content));
            continue;
        }
        let ports = content.strip_prefix("ports:").map(str::trim);
        list = ports.map(|_| indent);
        openings.extend(ports.into_iter().flat_map(|inline| inline.split(',')).filter_map(opening));
    }
    openings
}

/// `- "8080:80"`, or `published: 8080` from the long way to write it.
fn opening(entry: &str) -> Option<Opening> {
    let entry =
        entry.trim_matches(|character: char| character.is_whitespace() || "-[]\"'".contains(character));
    if let Some(published) = entry.strip_prefix("published:") {
        let port = with_defaults(published.trim_matches([' ', '"', '\''])).parse().ok()?;
        return Some(Opening { outside: port, inside: None });
    }
    mapping(entry)
}

/// The port of the laptop in `8080:80`, as `docker run -p` takes it.
pub(super) fn outside(entry: &str) -> Option<Port> {
    mapping(entry).map(|opening| opening.outside)
}

/// `[ADDRESS:]OUTSIDE:INSIDE[/tcp]`. A single port gets a random one outside, so it says nothing.
fn mapping(entry: &str) -> Option<Opening> {
    let entry = with_defaults(entry);
    let entry = entry.strip_suffix("/tcp").unwrap_or(&entry);
    let (rest, inside) = entry.rsplit_once(':')?;
    let outside = match rest.rsplit_once(':') {
        Some((address, outside)) if address.starts_with('[') || address.parse::<Ipv4Addr>().is_ok() => {
            outside
        }
        Some(_) => return None,
        None => rest,
    };
    // Of a range such as `8080-8090:80-90`, the first one.
    let first = |range: &str| range.split('-').next()?.parse().ok();
    Some(Opening { outside: first(outside)?, inside: Some(first(inside)?) })
}

/// `${PORT:-3000}` becomes `3000`. A variable without a default stays as it is.
pub(super) fn with_defaults(text: &str) -> String {
    let mut full = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, variable)) = rest.split_once("${") {
        full.push_str(before);
        let Some((inner, after)) = variable.split_once('}') else {
            rest = variable;
            break;
        };
        match inner.split_once('-') {
            Some((_, default)) => full.push_str(default),
            None => full.extend(["${", inner, "}"]),
        }
        rest = after;
    }
    full.push_str(rest);
    full
}
