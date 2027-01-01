use super::{
    app_names::{app_name, known_name},
    look::Look,
    names::{Known, known},
    programs::Role,
    strays::Strays,
    sums::Sums,
};
use crate::{AppGroup, GroupKind, ProcessKey, ProjectId, Stray};

/// An app without a name that people know must hold this much to be listed. Otherwise dozens of small
/// helpers would hide what matters.
const NOTABLE: u64 = 30 << 20;

/// Which group a process belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    /// A project that Kennel runs, by its place in the list of units.
    Project(usize),
    /// A dev server outside Kennel, by its place in the list.
    Stray(usize),
    /// An app, by the place of its topmost process.
    App(usize),
    /// Linux and the rest.
    System,
}

/// The processes of one app.
pub struct AppProcesses {
    /// The topmost ones. An app that is asked to quit passes that on to its helpers itself.
    pub tops: Vec<ProcessKey>,
    /// All of them.
    pub all: Vec<ProcessKey>,
}

/// The processes of the app that [`groups`] lists by this name.
pub fn app_processes(look: &Look<'_>, owners: &[Owner], name: &str) -> Option<AppProcesses> {
    let apps = app_sums(look, owners, &mut Sums::default());
    let app = named(look, &apps, &mut Sums::default())
        .into_iter()
        .find(|app| app.name == name && (app.is_known || app.sums.memory() >= NOTABLE))?;
    let key = |place: usize| look.at(place).key;
    let is_part = |owner: &Owner| matches!(owner, Owner::App(top) if app.tops.contains(top));
    let all = owners.iter().enumerate().filter(|(_, owner)| is_part(owner)).map(|(place, _)| key(place));
    Some(AppProcesses { all: all.collect(), tops: app.tops.iter().map(|&top| key(top)).collect() })
}

/// What each app uses, by the place of its topmost process. Adds what belongs to no app to `system`.
fn app_sums(look: &Look<'_>, owners: &[Owner], system: &mut Sums) -> Vec<Sums> {
    let mut apps = vec![Sums::default(); owners.len()];
    for (place, owner) in owners.iter().enumerate() {
        match *owner {
            Owner::App(top) => apps[top].add(look.at(place)),
            Owner::System => system.add(look.at(place)),
            Owner::Project(_) | Owner::Stray(_) => {}
        }
    }
    apps
}

/// Find the group of every process.
pub fn owners(look: &Look<'_>, strays: &Strays) -> Vec<Owner> {
    let mut owners = vec![Owner::System; look.tree.len()];
    let mut roles = vec![Role::Other; look.tree.len()];
    for place in look.tree.all() {
        let unit = look.unit(place).and_then(|unit| look.facts.units.iter().position(|other| other == unit));
        owners[place] = if let Some(unit) = unit {
            Owner::Project(unit)
        } else if let Some(stray) = strays.index_of(place) {
            Owner::Stray(stray)
        } else if look.is_mine(place) {
            roles[place] = look.quick_role(place);
            let parent = look.tree.parent(place);
            let above = parent.map_or((Owner::System, Role::Other), |parent| (owners[parent], roles[parent]));
            app_of(place, roles[place], above)
        } else {
            Owner::System
        };
    }
    owners
}

/// An app is the topmost process below the desktop, a shell or an AI tool, with all that it started.
fn app_of(place: usize, role: Role, (above, role_above): (Owner, Role)) -> Owner {
    match (role, above) {
        (Role::Desktop, _) => Owner::System,
        (Role::Terminal | Role::Agent(_), _) => Owner::App(place),
        (_, Owner::App(top)) if !matches!(role_above, Role::Terminal | Role::Prompt | Role::Agent(_)) => {
            Owner::App(top)
        }
        _ => Owner::App(place),
    }
}

/// Everything that uses memory, biggest first, and `Linux and the rest` at the end.
pub fn groups(look: &Look<'_>, strays: &Strays, owners: &[Owner]) -> Vec<AppGroup> {
    let mut system = Sums::default();
    let apps = app_sums(look, owners, &mut system);
    let mut groups: Vec<AppGroup> = projects(look).collect();
    groups.extend(strays.list.iter().map(|stray| AppGroup {
        kind: GroupKind::Stray(stray.key),
        name: stray_name(look, stray),
        memory: stray.memory,
        cpu: stray.cpu,
        processes: stray.processes.len(),
    }));
    for app in named(look, &apps, &mut system) {
        if app.is_known || app.sums.memory() >= NOTABLE {
            groups.push(group(GroupKind::App, app.name, &app.sums));
        } else {
            system.merge(app.sums);
        }
    }
    groups.sort_by(|a, b| b.memory.cmp(&a.memory).then_with(|| a.name.cmp(&b.name)));
    if system.count > 0 {
        groups.push(group(GroupKind::System, "Linux and the rest".to_owned(), &system));
    }
    groups
}

fn group(kind: GroupKind, name: String, sums: &Sums) -> AppGroup {
    AppGroup { kind, name, memory: sums.memory(), cpu: sums.cpu, processes: sums.count }
}

fn projects<'a>(look: &'a Look<'_>) -> impl Iterator<Item = AppGroup> + 'a {
    look.facts.units.iter().map(|unit| AppGroup {
        kind: GroupKind::Project(unit.project.clone()),
        name: project_name(look, &unit.project),
        memory: unit.memory,
        cpu: look.facts.unit_cpu.get(&unit.project).copied().unwrap_or(0.0),
        processes: unit.pids.len(),
    })
}

/// The name of a project. Its id, if it was removed from the list while it runs.
pub fn project_name(look: &Look<'_>, id: &ProjectId) -> String {
    let project = look.facts.projects.iter().find(|project| project.id == *id);
    project.map_or_else(|| id.to_string(), |project| project.name.clone())
}

/// The name of a dev server: the one it was saved with, if it was.
pub fn stray_name(look: &Look<'_>, stray: &Stray) -> String {
    stray.saved_as.as_ref().map_or_else(|| stray.name.clone(), |id| project_name(look, id))
}

struct App {
    name: String,
    is_known: bool,
    sums: Sums,
    /// The places of its topmost processes.
    tops: Vec<usize>,
}

/// Give every app a name, and put apps with the same name together.
///
/// The name of a program that nobody knows costs a read. So the small ones go to `rest` without one.
fn named(look: &Look<'_>, apps: &[Sums], rest: &mut Sums) -> Vec<App> {
    let mut list: Vec<App> = Vec::new();
    let mut unknown: Vec<(Vec<usize>, Sums)> = Vec::new();
    let mut add = |name: String, is_known: bool, sums: Sums, tops: Vec<usize>| match list
        .iter_mut()
        .find(|app| app.name == name)
    {
        Some(app) => {
            app.sums.merge(sums);
            app.is_known |= is_known;
            app.tops.extend(tops);
        }
        None => list.push(App { name, is_known, sums, tops }),
    };
    for (top, sums) in apps.iter().enumerate().filter(|(_, sums)| sums.count > 0) {
        let name = &look.at(top).name;
        if let Some(name) = known_name(look, top) {
            add(name.to_owned(), true, *sums, vec![top]);
        } else if matches!(known(name), Some(Known::Runtime | Known::Shell)) {
            add(app_name(look, top), false, *sums, vec![top]);
        } else if let Some((tops, all)) = unknown
            .iter_mut()
            .find(|(tops, _)| tops.first().is_some_and(|&other| look.at(other).name == *name))
        {
            all.merge(*sums);
            tops.push(top);
        } else {
            unknown.push((vec![top], *sums));
        }
    }
    for (tops, sums) in unknown {
        match tops.first() {
            Some(&top) if sums.memory() >= NOTABLE => add(app_name(look, top), false, sums, tops),
            _ => rest.merge(sums),
        }
    }
    list
}
