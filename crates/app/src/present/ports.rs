//! Every port in use, in a few words.

use kennel_core::{HolderKind, Overview, PortRow, Reach, words::one_line};

use crate::{
    messages::Task,
    ui::{Metal, PortFilter, PortItem},
};

/// The ports, lowest first.
pub fn ports(overview: &Overview, running: &[Task], filter: PortFilter) -> Vec<PortItem> {
    let item = |row: &PortRow| {
        let is_server = matches!(row.holder.kind, HolderKind::Project(_) | HolderKind::Stray(_));
        PortItem {
            port: row.port.to_string().into(),
            holder: holder(row).into(),
            kind: match &row.holder.kind {
                HolderKind::Project(_) => "Your project",
                HolderKind::Stray(_) => "Dev server outside Kennel",
                HolderKind::App(_) => "App",
                HolderKind::System { .. } => "System",
            }
            .into(),
            metal: match &row.holder.kind {
                HolderKind::Project(_) => Metal::Project,
                HolderKind::Stray(_) => Metal::Stray,
                _ => Metal::Elsewhere,
            },
            is_exposed: row.reach == Reach::Network,
            can_open: is_server,
            needs_password: matches!(row.holder.kind, HolderKind::System { .. }),
            can_close: !matches!(row.holder.kind, HolderKind::System { stop_command: None }),
            busy: is_closing(row, running),
        }
    };
    overview.ports.iter().filter(|row| fits(row, filter)).map(item).collect()
}

/// How many ports each filter shows: all, those of projects and dev servers, and those others can reach.
pub fn counts(overview: &Overview) -> [usize; 3] {
    [PortFilter::All, PortFilter::Mine, PortFilter::Exposed]
        .map(|filter| overview.ports.iter().filter(|row| fits(row, filter)).count())
}

fn fits(row: &PortRow, filter: PortFilter) -> bool {
    match filter {
        PortFilter::All => true,
        PortFilter::Mine => matches!(row.holder.kind, HolderKind::Project(_) | HolderKind::Stray(_)),
        PortFilter::Exposed => row.reach == Reach::Network,
    }
}

fn is_closing(row: &PortRow, running: &[Task]) -> bool {
    running.iter().any(|task| match (task, &row.holder.kind) {
        (Task::ClosePort { port, .. }, _) => *port == row.port,
        (Task::StopStrays(keys), HolderKind::Stray(key)) => keys.contains(key),
        (Task::Stop { id, .. }, HolderKind::Project(holder)) => id == holder,
        _ => false,
    })
}

/// Who holds the port, with the name that was saved for it.
fn holder(row: &PortRow) -> String {
    let name = one_line(&row.holder.name);
    match row.label.as_deref().map(one_line) {
        Some(label) if !label.is_empty() && !label.eq_ignore_ascii_case(&name) => format!("{name} ({label})"),
        _ => name,
    }
}

#[cfg(test)]
mod tests {
    use kennel_core::testing::demo_overview;

    use super::*;

    #[test]
    fn lists_ports_with_their_holders() {
        let mut overview = demo_overview();
        overview.ports[5].label = Some("shop database".into());
        overview.ports[0].label = Some("printing".into());

        let lines: Vec<String> = ports(&overview, &[], PortFilter::All)
            .iter()
            .map(|item| {
                format!("{} {}{}", item.port, item.holder, if item.is_exposed { ", exposed" } else { "" })
            })
            .collect();

        assert_eq!(
            lines,
            [
                "631 Printing",
                "3000 Ledgerly, exposed",
                "3001 debate-lab, exposed",
                "4000 IntentLedger",
                "5173 Portfolio",
                "5432 PostgreSQL (shop database)",
            ]
        );
    }

    #[test]
    fn filters_and_counts_the_same_way() {
        let overview = demo_overview();
        assert_eq!(counts(&overview), [6, 4, 2]);
        for (filter, count) in [(PortFilter::All, 6), (PortFilter::Mine, 4), (PortFilter::Exposed, 2)] {
            assert_eq!(ports(&overview, &[], filter).len(), count);
        }
    }

    #[test]
    fn a_port_is_busy_while_its_holder_is_stopped() {
        let overview = demo_overview();
        let task = Task::StopStrays(vec![overview.strays[0].key]);
        let items = ports(&overview, &[task], PortFilter::All);
        let busy: Vec<&str> = items.iter().filter(|item| item.busy).map(|item| item.port.as_str()).collect();
        assert_eq!(busy, ["3001"]);
    }
}
