use std::{cell::Cell, path::PathBuf, sync::Arc};

use super::{
    facts::Facts,
    names::{Known, known, lower},
    programs::{Role, role, role_by_name},
    tree::Tree,
};
use crate::{Listener, Process, ProcessDetails, Unit};

/// The facts of one look, with everything that several rules need from them.
pub struct Look<'a> {
    pub facts: &'a Facts<'a>,
    pub tree: Tree<'a>,
    /// The project that each process belongs to, if Kennel runs it.
    units: Vec<Option<&'a Unit>>,
    /// What was found out about each process so far.
    roles: Vec<Cell<Option<Role>>>,
}

impl<'a> Look<'a> {
    pub fn new(facts: &'a Facts<'a>) -> Self {
        let tree = Tree::new(facts.probe.snapshot());
        let mut units = vec![None; tree.len()];
        for unit in facts.units {
            for place in unit.pids.iter().filter_map(|&pid| tree.place(pid)) {
                units[place] = Some(unit);
            }
        }
        let roles = vec![Cell::new(None); tree.len()];
        Self { facts, tree, units, roles }
    }

    pub fn at(&self, place: usize) -> &'a Process {
        self.tree.at(place)
    }

    pub fn listeners(&self) -> &'a [Listener] {
        &self.facts.probe.snapshot().listeners
    }

    /// Whether it belongs to the user who runs Kennel. Threads of the kernel belong to nobody.
    pub fn is_mine(&self, place: usize) -> bool {
        let process = self.at(place);
        let is_kernel = process.resident == 0 && (process.key.pid == 2 || process.parent == 2);
        process.uid == self.facts.uid && !is_kernel
    }

    /// The project that a process belongs to, if Kennel runs it.
    pub fn unit(&self, place: usize) -> Option<&'a Unit> {
        self.units[place]
    }

    /// The project that opened this port, if Kennel runs it.
    pub fn unit_behind(&self, listener: &Listener) -> Option<&'a Unit> {
        let by_group = || self.facts.units.iter().find(|unit| unit.cgroup_id == listener.cgroup_id);
        let by_holder = || self.holders(listener).find_map(|place| self.unit(place));
        Some(listener.cgroup_id).filter(|&id| id != 0).and_then(|_| by_group()).or_else(by_holder)
    }

    /// The processes that hold a port and are still there, oldest first.
    pub fn holders(&self, listener: &'a Listener) -> impl Iterator<Item = usize> + '_ {
        listener.holders.iter().filter_map(|&key| self.tree.place_of(key))
    }

    /// Command line, program and folder. `None` once the process is gone.
    pub fn details(&self, place: usize) -> Option<Arc<ProcessDetails>> {
        self.facts.probe.details(self.at(place).key)
    }

    /// What a process is. It may read the command line, so it is meant for the few that matter.
    pub fn role(&self, place: usize) -> Role {
        self.remember(place, |process| {
            self.details(place).map_or_else(
                || role_by_name(&process.name).unwrap_or(Role::Other),
                |details| role(&process.name, &details),
            )
        })
    }

    /// The same without a read for programs that nobody knows. Shells and runtimes can be anything, so
    /// their command lines are read here too.
    pub fn quick_role(&self, place: usize) -> Role {
        match known(&lower(&self.at(place).name)) {
            Some(Known::Shell | Known::Runtime) => self.role(place),
            Some(Known::Agent(agent)) => Role::Agent(agent),
            Some(Known::Terminal) => Role::Terminal,
            Some(Known::Editor) => Role::Editor,
            Some(Known::Desktop) => Role::Desktop,
            Some(Known::Browser | Known::Helper | Known::Starter) | None => Role::Other,
        }
    }

    /// A process that ended stays in the list until its parent asks how. It has no memory any more.
    pub fn is_alive(&self, place: usize) -> bool {
        self.at(place).resident > 0
    }

    fn remember(&self, place: usize, find: impl FnOnce(&Process) -> Role) -> Role {
        if let Some(role) = self.roles[place].get() {
            return role;
        }
        let role = find(self.at(place));
        self.roles[place].set(Some(role));
        role
    }

    /// The project folder that a process works in.
    pub fn project_folder(&self, place: usize) -> Option<PathBuf> {
        self.facts.folders.root_of(self.details(place)?.cwd.as_deref()?)
    }
}
