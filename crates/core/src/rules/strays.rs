use std::path::{Path, PathBuf};

use super::{
    app_names::app_name,
    commands::{shorten, typed},
    facts::LEFT_RUNNING_AFTER,
    look::Look,
    names::{Known, is_for_apps, known, lower},
    ports::main_first,
    programs::{Role, program},
    sums::Sums,
};
use crate::{Listener, Origin, Port, Project, Stray, words};

/// The dev servers outside Kennel.
pub struct Strays {
    /// The ones left running first, then the newest.
    pub list: Vec<Stray>,
    /// For every process its place in `list`.
    owners: Vec<Option<usize>>,
}

/// A command that somebody typed and that holds a port.
struct Found {
    top: usize,
    /// The process that holds the port.
    holder: usize,
    /// The project folder.
    dir: PathBuf,
}

impl Strays {
    pub fn find(look: &Look<'_>) -> Self {
        let listeners: Vec<&Listener> = look
            .listeners()
            .iter()
            .filter(|listener| listener.uid == look.facts.uid && look.unit_behind(listener).is_none())
            .collect();
        let mut found: Vec<Found> = Vec::new();
        for listener in &listeners {
            let server =
                look.holders(listener).find_map(|holder| Some((holder, server_folder(look, holder)?)));
            let Some((holder, dir)) = server else { continue };
            let climbed = climb(look, holder, dir);
            if found.iter().all(|other| other.top != climbed.top) {
                found.push(climbed);
            }
        }
        let tops: Vec<usize> = found.iter().map(|found| found.top).collect();
        found.retain(|found| !is_inside_another(look, found.top, &tops));
        let mut list: Vec<Stray> = found.iter().map(|found| describe(look, found, &listeners)).collect();
        tell_apart(&mut list);
        match_projects(look, &mut list);
        list.sort_by_key(|stray| (!stray.left_running, std::cmp::Reverse(stray.since), stray.key));
        let mut owners = vec![None; look.tree.len()];
        for (index, stray) in list.iter().enumerate() {
            for place in stray.processes.iter().filter_map(|&key| look.tree.place_of(key)) {
                owners[place] = Some(index);
            }
        }
        Self { list, owners }
    }

    /// The dev server that a process belongs to.
    pub fn of(&self, place: usize) -> Option<&Stray> {
        self.list.get(self.owners[place]?)
    }

    /// The place in the list of the dev server that a process belongs to.
    pub fn index_of(&self, place: usize) -> Option<usize> {
        self.owners[place]
    }
}

/// The project folder of a process, if it can be a dev server.
fn server_folder(look: &Look<'_>, holder: usize) -> Option<PathBuf> {
    let process = look.at(holder);
    if !look.is_mine(holder) {
        return None;
    }
    let details = look.details(holder)?;
    let dir = look.project_folder(holder)?;
    let role = look.role(holder);
    let is_runtime = known(program(&process.name, &details)) == Some(Known::Runtime);
    let is_built_here = details.exe.as_deref().is_some_and(|exe| {
        exe.starts_with(&dir)
            || exe.starts_with(look.facts.home.join(".cache/go-build"))
            || is_from_go_run(exe)
    });
    (!role.stands_alone() && (is_runtime || is_built_here)).then_some(dir)
}

fn is_from_go_run(exe: &Path) -> bool {
    exe.strip_prefix("/tmp").is_ok_and(|rest| rest.to_string_lossy().starts_with("go-build"))
}

/// Go from the process that holds a port up to what somebody typed.
fn climb(look: &Look<'_>, holder: usize, dir: PathBuf) -> Found {
    let mut found = Found { top: holder, holder, dir };
    while let Some(parent) = look.tree.parent(found.top) {
        if !look.is_mine(parent) || look.unit(parent).is_some() {
            break;
        }
        let is_only_child = || look.tree.children(parent).filter(|&child| look.is_alive(child)).count() <= 1;
        match look.role(parent) {
            // The folder of a shell says nothing: `sh -c 'cd web && npm start'` may run from anywhere.
            Role::Wrapper if is_only_child() => {}
            role @ (Role::Helper | Role::Starter) => {
                let folder = look.details(parent).and_then(|details| details.cwd.clone());
                if folder.is_some() {
                    let around = look.project_folder(parent).filter(|around| found.dir.starts_with(around));
                    let Some(around) = around else { break };
                    if !is_only_child() && (role != Role::Starter || !are_all_inside(look, parent, &around)) {
                        break;
                    }
                    found.dir = around;
                } else if !is_only_child() {
                    break;
                }
            }
            _ => break,
        }
        found.top = parent;
    }
    found
}

/// Whether everything that a process started belongs to the project, or to no project at all.
fn are_all_inside(look: &Look<'_>, parent: usize, dir: &Path) -> bool {
    look.tree
        .children(parent)
        .all(|child| look.project_folder(child).is_none_or(|folder| folder.starts_with(dir)))
}

/// A server can start another one that also holds a port. Stopping the first ends both, so they are one.
fn is_inside_another(look: &Look<'_>, top: usize, tops: &[usize]) -> bool {
    look.tree
        .ancestors(top)
        .take_while(|&place| look.is_mine(place) && !look.role(place).stands_alone())
        .any(|place| tops.contains(&place))
}

fn describe(look: &Look<'_>, found: &Found, listeners: &[&Listener]) -> Stray {
    let family = look.tree.family(found.top, |place| {
        look.is_mine(place) && look.unit(place).is_none() && !look.role(place).stands_alone()
    });
    let own = || {
        let is_held = |listener| look.holders(listener).any(|holder| family.contains(&holder));
        listeners.iter().filter(move |listener| is_held(listener))
    };
    let mut ports: Vec<Port> = own().map(|listener| listener.port).collect();
    let command = typed(look, found.top, &found.dir);
    main_first(&mut ports, None, &command);
    let (origin, is_watched) = origin(look, found);
    let is_service = own().any(|listener| listener.cgroup.as_deref().is_some_and(is_set_up));
    let since = look.at(found.top).started_at;
    let age = look.facts.probe.snapshot().taken_at.duration_since(since).unwrap_or_default();
    let has_visitors = ports.iter().any(|port| look.facts.visitors.get(port).is_some_and(|&count| count > 0));
    let sums: Sums = family.iter().map(|&place| look.at(place)).collect();
    Stray {
        key: look.at(found.top).key,
        name: name_for_people(&look.facts.folders.name_of(&found.dir), &found.dir),
        dir: found.dir.clone(),
        command,
        ports,
        origin,
        since,
        left_running: !is_watched && !is_service && !has_visitors && age >= LEFT_RUNNING_AFTER,
        cpu: sums.cpu,
        memory: sums.memory(),
        processes: family.iter().map(|&place| look.at(place).key).collect(),
        saved_as: None,
    }
}

/// Whether a cgroup belongs to a service that somebody set up, so that its programs run on purpose.
fn is_set_up(cgroup: &str) -> bool {
    let mut units = cgroup.split('/').filter_map(|part| part.strip_suffix(".service"));
    // Everything of a user is below the service that is this user's own systemd.
    units.any(|unit| !unit.starts_with("user@") && !is_for_apps(&lower(unit)))
}

/// Names come from files that anybody can write, so they may be empty, endless or full of tricks.
fn name_for_people(name: &str, dir: &Path) -> String {
    let folder = || words::one_line(&dir.file_name().unwrap_or_default().to_string_lossy());
    let name = Some(words::one_line(name)).filter(|name| !name.is_empty()).unwrap_or_else(folder);
    if name.is_empty() { "Unnamed project".to_owned() } else { shorten(&name, 60) }
}

/// Who started it, and whether whoever that was is still there.
fn origin(look: &Look<'_>, found: &Found) -> (Origin, bool) {
    let mut agent = None;
    let mut app = None;
    let (mut has_terminal, mut has_prompt) = (false, false);
    for place in look.tree.ancestors(found.top).filter(|&place| look.is_mine(place)) {
        match look.role(place) {
            Role::Agent(found) => agent = agent.or(Some(found)),
            Role::Editor | Role::Keeper => app = app.or(Some(place)),
            Role::Terminal => has_terminal = true,
            // Its terminal may be one that Kennel doesn't know, or the other end of an SSH connection.
            Role::Prompt => has_prompt |= look.at(place).has_terminal,
            _ => {}
        }
    }
    let is_watched = agent.is_some() || app.is_some() || has_terminal || has_prompt;
    let mark = |place| look.details(place).and_then(|details| details.agent);
    let origin = if let Some(agent) = mark(found.holder).or_else(|| mark(found.top)).or(agent) {
        Origin::Agent(agent)
    } else if has_terminal {
        Origin::Terminal
    } else if let Some(app) = app {
        Origin::App(app_name(look, app))
    } else if has_prompt {
        Origin::Terminal
    } else {
        Origin::Unknown
    };
    (origin, is_watched)
}

/// Two projects can have the same name. The folder above tells them apart.
fn tell_apart(list: &mut [Stray]) {
    let is_double: Vec<bool> = list
        .iter()
        .map(|stray| list.iter().any(|other| other.name == stray.name && other.dir != stray.dir))
        .collect();
    for (stray, _) in list.iter_mut().zip(is_double).filter(|(_, is_double)| *is_double) {
        let above = stray.dir.parent().and_then(Path::file_name).unwrap_or_default();
        let above = words::one_line(&above.to_string_lossy());
        if !above.is_empty() {
            stray.name = format!("{} ({})", stray.name, shorten(&above, 60));
        }
    }
}

/// Find the saved project that each dev server is. The same port says more than the same command, and a
/// project in the very folder more than one further up.
fn match_projects(look: &Look<'_>, list: &mut [Stray]) {
    let is_off = |project: &&Project| look.facts.units.iter().all(|unit| unit.project != project.id);
    let mut matches = Vec::new();
    for project in look.facts.projects.iter().filter(is_off) {
        for (index, stray) in list.iter().enumerate() {
            let cwd = look.tree.place_of(stray.key).and_then(|top| look.details(top)?.cwd.clone());
            let is_here =
                project.dir == stray.dir || cwd.as_ref().is_some_and(|cwd| cwd.starts_with(&project.dir));
            let has_port = project.port.is_some_and(|port| stray.ports.contains(&port));
            // The same words mean something else in another folder, such as `npm start` in each package.
            // From a folder below the project folder, the command starts with `cd`.
            let plain = stray.command.split_once(" && ").map_or("", |(_, plain)| plain);
            let has_command = (project.dir == stray.dir && project.command == stray.command)
                || (cwd.as_ref() == Some(&project.dir) && project.command == plain);
            let rank = if is_here && has_port {
                0
            } else if has_command {
                1
            } else if has_port && serves_only(look, stray, &project.dir) {
                2
            } else {
                continue;
            };
            matches.push((rank, std::cmp::Reverse(project.dir.as_os_str().len()), index, project));
        }
    }
    matches.sort_by_key(|&(rank, depth, index, _)| (rank, depth, index));
    for (.., index, project) in matches {
        let is_taken = list.iter().any(|stray| stray.saved_as.as_ref() == Some(&project.id));
        let Some(stray) = list.get_mut(index).filter(|stray| stray.saved_as.is_none() && !is_taken) else {
            continue;
        };
        stray.saved_as = Some(project.id.clone());
        main_first(&mut stray.ports, project.port, &stray.command);
    }
}

/// Whether every port of a dev server is held by a program that works in this folder. A repository can start
/// one of its projects from its own folder, as in `pnpm --filter web dev`.
fn serves_only(look: &Look<'_>, stray: &Stray, dir: &Path) -> bool {
    let is_part = |&place: &usize| stray.processes.contains(&look.at(place).key);
    let mut holders = look.listeners().iter().filter_map(|listener| look.holders(listener).find(is_part));
    holders.all(|holder| {
        look.details(holder)
            .is_some_and(|details| details.cwd.as_ref().is_some_and(|cwd| cwd.starts_with(dir)))
    })
}
