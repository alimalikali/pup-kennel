use std::{net::Ipv4Addr, path::Path};

use super::{
    compose, settings,
    steps::{Step, steps},
    tools,
};
use crate::Port;

/// The port that a command will listen on, if its options or the folder's files say so.
///
/// Options in the command count most, then the scripts it runs, then the settings of the tool, and last
/// what the tool usually takes.
pub fn port_of(command: &str, dir: &Path) -> Option<Port> {
    let steps = steps(command, dir);
    let programs = || steps.iter().filter(|step| !step.runs_script);
    steps
        .iter()
        .find_map(|step| written_port(&step.words))
        .or_else(|| programs().find_map(|step| tools::find(&step.words)?.port(&step.dir)))
        .or_else(|| match programs().next_back()? {
            containers if starts_containers(containers) => compose::port(&containers.words, &containers.dir),
            program => settings::environment_port(&program.dir),
        })
}

fn starts_containers(step: &Step) -> bool {
    let has = |wanted: &str| step.words.iter().any(|word| word == wanted);
    has("up") && (has("compose") || has("docker-compose") || has("podman-compose"))
}

/// The port that the words of a program call name.
fn written_port(words: &[String]) -> Option<Port> {
    let mut previous = "";
    words.iter().find_map(|word| {
        let option = std::mem::replace(&mut previous, word);
        port_in_word(option, word)
    })
}

fn port_in_word(previous: &str, word: &str) -> Option<Port> {
    let any =
        |value: &str| number(value).or_else(|| behind_address(value)).or_else(|| compose::outside(value));
    if let Some((name, value)) = word.split_once('=') {
        return match name {
            "PORT" | "--port" | "--server.port" | "--listen" | "--publish" => any(value),
            "--bind" | "--addr" | "--address" | "--http" => behind_address(value),
            _ => None,
        };
    }
    match previous {
        "--port" | "-p" | "-P" | "--server.port" | "--listen" | "-l" | "--publish" | "-dp" => any(word),
        "runserver" | "http.server" => number(word).or_else(|| behind_address(word)),
        "--proxy" => None,
        _ => word.strip_prefix("-p").and_then(any).or_else(|| behind_address(word)),
    }
}

/// `3000`, or `${PORT:-3000}`.
fn number(text: &str) -> Option<Port> {
    compose::with_defaults(text).parse().ok()
}

/// The port in `0.0.0.0:8000`, `localhost:8000`, `[::]:8000`, `:8000`, or `0:8000` as Django writes it.
fn behind_address(text: &str) -> Option<Port> {
    let (address, port) = text.rsplit_once(':')?;
    let is_address = matches!(address, "" | "0" | "*" | "localhost")
        || address.starts_with('[')
        || address.parse::<Ipv4Addr>().is_ok();
    is_address.then(|| number(port)).flatten()
}
