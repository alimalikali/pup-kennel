use super::{
    names::{Known, known},
    programs::{Role, role},
    tree::Tree,
};
use crate::{ProcessKey, Unit, traits::Probe};

/// What a running project opened for a person, with everything that this started: a browser or an editor. It
/// must neither sleep nor end with the project.
///
/// An editor that holds a port is a server itself, such as `code-server`, and belongs to the project.
pub fn guests(probe: &dyn Probe, unit: &Unit) -> Vec<ProcessKey> {
    let snapshot = probe.snapshot();
    let tree = Tree::new(snapshot);
    let holds_port = |key: &ProcessKey| snapshot.listeners.iter().any(|open| open.holders.contains(key));
    let mut guests = Vec::new();
    for place in unit.pids.iter().filter_map(|&pid| tree.place(pid)) {
        let process = tree.at(place);
        if !matches!(known(&process.name), Some(Known::Browser | Known::Editor)) {
            continue;
        }
        let Some(details) = probe.details(process.key) else { continue };
        let family = tree.family(place, |below| unit.pids.contains(&tree.at(below).key.pid));
        let family: Vec<ProcessKey> = family.into_iter().map(|place| tree.at(place).key).collect();
        match role(&process.name, &details) {
            Role::Browser => guests.extend(family),
            Role::Editor if !family.iter().any(holds_port) => guests.extend(family),
            _ => {}
        }
    }
    guests.sort_unstable();
    guests.dedup();
    guests
}
