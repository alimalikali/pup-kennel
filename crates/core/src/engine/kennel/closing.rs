//! Freeing ports and ending dev servers that Kennel did not start.

use std::time::Duration;

use super::{CloseError, Closed, Kennel, StopError};
use crate::{
    Holder, HolderKind, Overview, Port, ProcessKey, ProjectId, Snapshot, Stray, rules::with_descendants,
    traits::Stop,
};

/// What closing a port ends.
struct Plan {
    /// Who holds the port.
    holder: Holder,
    /// Projects that Kennel runs.
    projects: Vec<ProjectId>,
    /// Everything else.
    processes: Vec<ProcessKey>,
    /// The other ports of the same holders.
    other_ports: Vec<Port>,
    /// Who else holds the port and can only be stopped by root.
    out_of_reach: Vec<Holder>,
}

impl Kennel {
    /// Time between two looks at a port that should become free.
    pub(super) const PORT_PAUSE: Duration = Duration::from_millis(10);

    /// Free a port, whoever holds it.
    ///
    /// A project that Kennel runs is stopped completely. For anything else the whole command that
    /// somebody typed is stopped, not only the process that holds the port, because `npm run dev`
    /// would otherwise leave its other processes behind. Never touches the shell, terminal, editor or
    /// AI tool that started it.
    ///
    /// Without `sure`, a holder that is not a dev server is left alone and
    /// [`CloseError::NotADevServer`] is returned.
    pub fn close_port(&self, port: Port, sure: bool) -> Result<Closed, CloseError> {
        self.close_port_as(port, sure, Stop::Gently)
    }

    /// The same as [`Self::close_port`], and says how to stop. [`Stop::Now`] forces everybody at once.
    pub fn close_port_as(&self, port: Port, sure: bool, how: Stop) -> Result<Closed, CloseError> {
        let plan = self.look(|snapshot, overview| self.plan(snapshot, &overview, port, sure))??;
        for project in &plan.projects {
            self.stop_unit(project, how)?;
        }
        if !plan.processes.is_empty() {
            let grace = if how == Stop::Now { Duration::ZERO } else { Self::GRACE };
            self.terminator.terminate(&plan.processes, grace)?;
        }
        let ended_at = self.clock.now();
        let rows = loop {
            let rows = self.look(|_, overview| overview.ports)?;
            let mut holders = rows.iter().filter(|row| row.port == port).map(|row| &row.holder);
            let Some(holder) = holders.find(|holder| !plan.out_of_reach.contains(holder)) else { break rows };
            if self.clock.now().saturating_sub(ended_at) >= Self::PORT_RELEASE {
                return Err(CloseError::TakenAgain { port, holder: holder.clone() });
            }
            self.clock.pause(Self::PORT_PAUSE);
        };
        if let Some(left) = rows.iter().find(|row| row.port == port) {
            return Err(needs_root(port, &left.holder));
        }
        let is_free = |port: &Port| rows.iter().all(|row| row.port != *port);
        let also_closed = plan.other_ports.into_iter().filter(is_free).collect();
        Ok(Closed { port, holder: plan.holder, also_closed })
    }

    /// Stop a dev server that runs outside Kennel.
    pub fn stop_stray(&self, stray: &Stray) -> Result<(), StopError> {
        let processes = self.look(|snapshot, overview| {
            // It may have started more helpers since somebody saw it.
            let now = overview.strays.into_iter().find(|other| other.key == stray.key);
            let processes = now.map_or_else(|| stray.processes.clone(), |now| now.processes);
            self.spare_own_line(snapshot, processes)
        })?;
        Ok(self.terminator.terminate(&processes, Self::GRACE)?)
    }

    /// Decide what to end, before anything is ended.
    fn plan(
        &self,
        snapshot: &Snapshot,
        overview: &Overview,
        port: Port,
        sure: bool,
    ) -> Result<Plan, CloseError> {
        let own_line = self.own_line(snapshot);
        let (mut holders, mut projects, mut processes, mut out_of_reach) = (vec![], vec![], vec![], vec![]);
        for holder in overview.ports.iter().filter(|row| row.port == port).map(|row| &row.holder) {
            let refused = || CloseError::NotADevServer { port, holder: holder.clone() };
            match &holder.kind {
                HolderKind::System { .. } => {
                    out_of_reach.push(holder.clone());
                    continue;
                }
                HolderKind::Project(id) => projects.push(id.clone()),
                HolderKind::Stray(key) | HolderKind::App(key) if own_line.contains(&key.pid) => {
                    return Err(refused());
                }
                HolderKind::Stray(key) => {
                    let stray = overview.strays.iter().find(|stray| stray.key == *key);
                    processes.extend(stray.into_iter().flat_map(|stray| stray.processes.iter().copied()));
                }
                HolderKind::App(_) if !sure => return Err(refused()),
                HolderKind::App(key) => processes.extend(with_descendants(snapshot, *key)),
            }
            holders.push(holder);
        }
        let Some(&holder) = holders.first() else {
            return Err(out_of_reach
                .first()
                .map_or(CloseError::Free(port), |holder| needs_root(port, holder)));
        };
        let other_ports =
            overview.ports.iter().filter(|row| row.port != port && holders.contains(&&row.holder));
        Ok(Plan {
            holder: holder.clone(),
            other_ports: other_ports.map(|row| row.port).collect(),
            projects,
            processes: self.spare_own_line(snapshot, processes),
            out_of_reach,
        })
    }

    /// Leave out what must never be ended, see [`Self::own_line`].
    pub(super) fn spare_own_line(
        &self,
        snapshot: &Snapshot,
        mut processes: Vec<ProcessKey>,
    ) -> Vec<ProcessKey> {
        let own_line = self.own_line(snapshot);
        processes.retain(|process| !own_line.contains(&process.pid));
        processes
    }

    /// This process, everything above it, and the first process of the system. If one of them ended, this
    /// one would end with it and could not say what happened.
    pub(super) fn own_line(&self, snapshot: &Snapshot) -> Vec<u32> {
        let mut line = vec![1];
        let mut next = Some(self.own_pid);
        // The list was read while processes came and went, so it may even hold a circle.
        while let Some(pid) = next.filter(|pid| !line.contains(pid)) {
            line.push(pid);
            next = snapshot.process(pid).map(|process| process.parent);
        }
        line
    }
}

fn needs_root(port: Port, holder: &Holder) -> CloseError {
    let stop_command = match &holder.kind {
        HolderKind::System { stop_command } => stop_command.clone(),
        _ => None,
    };
    CloseError::NeedsRoot { port, name: holder.name.clone(), stop_command }
}
