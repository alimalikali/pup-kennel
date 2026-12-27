//! Every port in use, in a few words.

use kennel_core::{Overview, PortRow, Reach, words::one_line};

use crate::ui::PortItem;

/// The ports, lowest first.
pub fn ports(overview: &Overview) -> Vec<PortItem> {
    let item = |row: &PortRow| PortItem {
        port: row.port.to_string().into(),
        holder: holder(row).into(),
        note: if row.reach == Reach::Network { "open to your network".into() } else { "".into() },
    };
    overview.ports.iter().map(item).collect()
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

        let lines: Vec<String> = ports(&overview)
            .iter()
            .map(|item| format!("{} {} {}", item.port, item.holder, item.note).trim_end().to_owned())
            .collect();

        assert_eq!(
            lines,
            [
                "631 Printing",
                "3000 Ledgerly open to your network",
                "3001 debate-lab open to your network",
                "4000 IntentLedger",
                "5173 Portfolio",
                "5432 PostgreSQL (shop database)",
            ]
        );
    }
}
