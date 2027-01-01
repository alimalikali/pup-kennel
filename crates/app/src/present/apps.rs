//! Every app that is open, and what it uses.

use kennel_core::{
    AppGroup, GroupKind, Overview,
    traits::Stop,
    words::{bytes, one_line, percent},
};

use crate::{
    messages::Task,
    ui::{AppItem, Share},
};

/// The name of the group with this window in it.
const OWN_NAME: &str = "Pup Kennel";

/// The apps, and projects and dev servers between them. Linux comes last, because nobody can quit it.
pub fn apps(overview: &Overview, running: &[Task], by_processor: bool) -> Vec<AppItem> {
    let mut groups: Vec<&AppGroup> = overview.groups.iter().collect();
    groups.sort_by(|a, b| {
        let by_use = if by_processor { b.cpu.total_cmp(&a.cpu) } else { b.memory.cmp(&a.memory) };
        (a.kind == GroupKind::System).cmp(&(b.kind == GroupKind::System)).then(by_use)
    });
    let total = overview.machine.memory.total.max(1) as f32;
    let cores = f32::from(overview.machine.cores.max(1)) * 100.0;
    let item = |group: &&AppGroup| {
        let name = one_line(&group.name);
        let quitting = running.iter().find_map(|task| match task {
            Task::QuitApp { name, how } if *name == group.name => Some(*how),
            _ => None,
        });
        let processes = match group.processes {
            1 => "1 process".to_owned(),
            count => format!("{count} processes"),
        };
        AppItem {
            initial: name
                .chars()
                .next()
                .map(|letter| letter.to_uppercase().to_string())
                .unwrap_or_default()
                .into(),
            detail: match (quitting, &group.kind) {
                (Some(Stop::Gently), _) => "Asked to quit…".to_owned(),
                (Some(Stop::Now), _) => "Ending…".to_owned(),
                (None, GroupKind::Project(_)) => format!("Project, {processes}"),
                (None, GroupKind::Stray(_)) => format!("Dev server, {processes}"),
                (None, _) => processes,
            }
            .into(),
            memory: bytes(group.memory).into(),
            memory_share: (group.memory as f32 / total).clamp(0.0, 1.0),
            processor: percent(group.cpu).into(),
            processor_share: (group.cpu / cores).clamp(0.0, 1.0),
            kind: match group.kind {
                GroupKind::Project(_) | GroupKind::Stray(_) => Share::Projects,
                GroupKind::App => Share::App,
                GroupKind::System => Share::System,
            },
            can_quit: group.kind == GroupKind::App && group.name != OWN_NAME,
            busy: quitting.is_some(),
            key: group.name.as_str().into(),
            name: name.into(),
        }
    };
    groups.iter().map(item).collect()
}

#[cfg(test)]
mod tests {
    use kennel_core::testing::demo_overview;

    use super::*;

    fn names(items: &[AppItem]) -> Vec<&str> {
        items.iter().map(|item| item.name.as_str()).collect()
    }

    #[test]
    fn sorts_by_what_somebody_looks_for_and_linux_is_always_last() {
        let overview = demo_overview();
        let by_memory = apps(&overview, &[], false);
        assert_eq!(names(&by_memory)[..3], ["Chrome", "VS Code", "Slack"]);
        let by_processor = apps(&overview, &[], true);
        assert_eq!(names(&by_processor)[..3], ["Chrome", "VS Code", "debate-lab"]);
        for items in [by_memory, by_processor] {
            assert_eq!(items.last().unwrap().name, "Linux and the rest");
        }
    }

    #[test]
    fn only_apps_can_be_quit_and_never_kennel_itself() {
        let mut overview = demo_overview();
        overview.groups[2].name = OWN_NAME.into();
        let items = apps(&overview, &[], false);
        let can_quit: Vec<&str> =
            items.iter().filter(|item| item.can_quit).map(|item| item.name.as_str()).collect();
        assert_eq!(can_quit, ["Chrome", "Slack"]);
    }

    #[test]
    fn says_that_an_app_was_asked() {
        let task = Task::QuitApp { name: "Chrome".into(), how: Stop::Gently };
        let chrome = apps(&demo_overview(), &[task], false).remove(0);
        assert_eq!((chrome.detail.as_str(), chrome.busy), ("Asked to quit…", true));
    }
}
