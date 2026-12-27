use std::collections::HashSet;

use super::{laptops, look};
use crate::{HolderKind, words};

#[test]
fn on_every_laptop_nothing_is_counted_twice_and_nobody_loses_a_window() {
    for laptop in laptops::all().into_iter().chain((0..500).map(laptops::random)) {
        let name = laptop.name;
        let overview = look(&laptop.linux, &laptop.projects);
        let mut seen = HashSet::new();
        for key in overview.strays.iter().flat_map(|stray| &stray.processes) {
            assert!(seen.insert(key), "{name}: {} is part of two dev servers", key.pid);
            assert!(!laptop.untouchable.contains(&key.pid), "{name}: {} would be stopped", key.pid);
        }
        let state = laptop.linux.state();
        let counted: usize = overview.groups.iter().map(|group| group.processes).sum();
        assert_eq!(counted, state.snapshot.processes.len(), "{name}: every process is in one group");
        assert!(
            state.units.iter().flat_map(|unit| &unit.pids).all(|pid| seen.iter().all(|key| key.pid != *pid))
        );
        for stray in &overview.strays {
            assert!(!stray.ports.is_empty() && stray.processes[0] == stray.key, "{name}: {stray:?}");
            assert!(is_readable(&stray.name) && is_readable(&stray.command), "{name}: {stray:?}");
        }
        for row in &overview.ports {
            let is_known = match &row.holder.kind {
                HolderKind::Stray(key) => overview.strays.iter().any(|stray| stray.key == *key),
                HolderKind::App(key) => {
                    state.snapshot.process(key.pid).is_some_and(|holder| holder.key == *key)
                }
                HolderKind::Project(id) => state.units.iter().any(|unit| unit.project == *id),
                HolderKind::System { .. } => true,
            };
            assert!(is_known && is_readable(&row.holder.name), "{name}: {row:?}");
        }
        for group in &overview.groups {
            assert!(is_readable(&group.name), "{name}: {group:?}");
        }
        assert!(is_readable(&overview.headline.text), "{name}");
    }
}

/// Whether a text has something to read, on one line, without signs that change what is around it.
fn is_readable(text: &str) -> bool {
    !text.trim().is_empty() && words::one_line(text) == text && text.chars().count() <= 300
}

#[test]
fn the_same_facts_give_the_same_answer() {
    for laptop in laptops::all() {
        let first = look(&laptop.linux, &laptop.projects);
        assert_eq!(look(&laptop.linux, &laptop.projects), first, "{}", laptop.name);
    }
}
