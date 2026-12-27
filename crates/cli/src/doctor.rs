//! `kennel doctor`: what this laptop has for Kennel.
//!
//! People send this text when something does not work. So it names no projects and no commands, and it
//! shows the home folder as `~`.

use std::{fs, path::Path};

use kennel_core::{Check, Verdict, words::one_line};

use crate::{
    exit::{Exit, Failure},
    output::page::{Page, Tone},
    wiring::Parts,
};

/// Look at everything and give a verdict in one line each.
pub fn doctor(parts: &Parts, page: &mut Page) -> Result<(), Failure> {
    let mut checks = kennel_runner::checks(&parts.paths);
    checks.extend(kennel_probe::checks());
    checks.push(saved_projects(parts));
    report(&checks, &places(parts), &parts.paths.home, page);
    if checks.iter().any(|check| check.verdict == Verdict::Missing) {
        return Err(Failure::new(Exit::Lacking, "This laptop lacks something that Kennel needs"));
    }
    Ok(())
}

fn saved_projects(parts: &Parts) -> Check {
    let (verdict, note) = match parts.store.load() {
        Ok(saved) => {
            (Verdict::Good, format!("The file can be read. Projects in it: {}.", saved.projects.len()))
        }
        // The reason may name a project.
        Err(_) => (Verdict::Missing, "They can't be read. To see why, run: kennel list".to_owned()),
    };
    Check { what: "Saved projects", verdict, note }
}

fn places(parts: &Parts) -> Vec<(&'static str, String)> {
    let paths = &parts.paths;
    let shown = |path: &Path| path.display().to_string();
    vec![
        ("Kennel", format!("{} at {}", env!("CARGO_PKG_VERSION"), shown(&parts.program))),
        ("System", system(Path::new("/"))),
        ("Projects", shown(&paths.store)),
        ("Output", shown(&paths.logs)),
        ("Session", shown(&paths.runtime)),
    ]
}

/// The name of the distribution and the version of Linux.
fn system(root: &Path) -> String {
    let read = |file| fs::read_to_string(root.join(file)).unwrap_or_default();
    let release = read("etc/os-release");
    let name = release.lines().find_map(|line| line.strip_prefix("PRETTY_NAME="));
    let name = name.unwrap_or("An unknown system").trim_matches('"');
    one_line(&format!("{name}, Linux {}", read("proc/sys/kernel/osrelease")))
}

fn report(checks: &[Check], places: &[(&str, String)], home: &Path, page: &mut Page) {
    let home = home.display().to_string();
    let without_home = |text: &str| if home.len() > 1 { text.replace(&home, "~") } else { text.to_owned() };
    for (what, place) in places {
        page.line(format!("{what:<9} {}", without_home(place)));
    }
    page.gap();
    let widest = checks.iter().map(|check| check.what.len()).max().unwrap_or_default();
    for Check { what, verdict, note } in checks {
        let (word, tone) = match verdict {
            Verdict::Good => ("good", Tone::Awake),
            Verdict::Limited => ("limited", Tone::Asleep),
            Verdict::Missing => ("missing", Tone::Warning),
        };
        page.add(&format!("{word:<9} "), tone);
        page.line(format!("{what:<widest$}  {}", one_line(&without_home(note))));
    }
}
