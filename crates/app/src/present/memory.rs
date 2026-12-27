//! Where the memory is, as one bar with a label under each part.

use kennel_core::{
    AppGroup, GroupKind, Machine,
    words::{bytes, one_line},
};

use crate::ui::{MemoryPart, Share};

/// More parts than this can't be told apart.
const MOST_PARTS: usize = 6;
/// Space between a label and the next one.
const GAP: f32 = 10.0;

struct Part {
    name: String,
    memory: u64,
    kind: Share,
}

impl Part {
    /// The width its label needs.
    fn need(&self) -> f32 {
        text_width(&self.name).max(text_width(&bytes(self.memory))) + GAP
    }
}

/// The parts of a bar that is `width` wide, left to right. Every part is wide enough for its label.
///
/// Projects and dev servers are one part. Apps that are too small for a label are `Other apps`, and if
/// even those are too small together, they count as the rest.
pub fn memory(groups: &[AppGroup], machine: &Machine, width: f32) -> Vec<MemoryPart> {
    if machine.memory.total == 0 || width <= 0.0 {
        return Vec::new();
    }
    let sum = |wanted: fn(&GroupKind) -> bool| {
        groups.iter().filter(|group| wanted(&group.kind)).map(|group| group.memory).sum::<u64>()
    };
    let projects = sum(|kind| matches!(kind, GroupKind::Project(_) | GroupKind::Stray(_)));
    let grouped: u64 = groups.iter().map(|group| group.memory).sum();
    let mut rest = sum(|kind| *kind == GroupKind::System) + machine.memory.used.saturating_sub(grouped);

    let mut apps: Vec<Part> = groups
        .iter()
        .filter(|group| group.kind == GroupKind::App && group.memory > 0)
        .map(|group| Part { name: one_line(&group.name), memory: group.memory, kind: Share::App })
        .collect();
    apps.sort_by_key(|app| std::cmp::Reverse(app.memory));

    let mut others = 0;
    loop {
        // Two parts are always there: the rest, and what is free.
        let taken = 2 + usize::from(projects > 0) + usize::from(others > 0);
        let too_many = apps.len() + taken > MOST_PARTS;
        if !too_many {
            let parts = arrange(&apps, others, projects, rest, machine.memory.free());
            let widths = widths(&parts, width);
            let is_narrow = |(part, width): (&Part, &f32)| part.kind == Share::App && *width < part.need();
            if !parts.iter().zip(&widths).any(is_narrow) {
                return place(parts, &widths, width);
            }
        }
        match apps.pop() {
            Some(smallest) => others += smallest.memory,
            None => rest += std::mem::take(&mut others),
        }
    }
}

fn place(parts: Vec<Part>, widths: &[f32], width: f32) -> Vec<MemoryPart> {
    let mut start = 0.0;
    parts
        .into_iter()
        .zip(widths)
        .map(|(part, own)| {
            let (begins, part_of_all) = (start, own / width);
            start += part_of_all;
            MemoryPart {
                name: part.name.into(),
                size: bytes(part.memory).into(),
                start: begins,
                part: part_of_all,
                kind: part.kind,
            }
        })
        .collect()
}

fn arrange(apps: &[Part], others: u64, projects: u64, rest: u64, free: u64) -> Vec<Part> {
    let part = |name: &str, memory: u64, kind: Share| Part { name: name.to_owned(), memory, kind };
    let mut parts: Vec<Part> = apps.iter().map(|app| part(&app.name, app.memory, Share::App)).collect();
    if projects > 0 {
        let place = parts.partition_point(|app| app.memory >= projects);
        parts.insert(place, part("Projects", projects, Share::Projects));
    }
    if others > 0 {
        parts.push(part("Other apps", others, Share::App));
    }
    parts.push(part("Linux and the rest", rest, Share::System));
    parts.push(part("Free", free, Share::Free));
    parts
}

/// How wide each part is. Projects, the rest and what is free are always there, so when one of them is
/// too small for its label it gets the width of the label, and the others share what is left.
fn widths(parts: &[Part], width: f32) -> Vec<f32> {
    let mut fixed = vec![false; parts.len()];
    loop {
        let left: f32 = width
            - parts.iter().zip(&fixed).filter(|(_, fixed)| **fixed).map(|(part, _)| part.need()).sum::<f32>();
        let shared: u64 =
            parts.iter().zip(&fixed).filter(|(_, fixed)| !**fixed).map(|(part, _)| part.memory).sum();
        let own = |part: &Part| left.max(0.0) * (part.memory as f64 / shared.max(1) as f64) as f32;
        let narrow = parts
            .iter()
            .zip(&fixed)
            .position(|(part, fixed)| !fixed && part.kind != Share::App && own(part) < part.need());
        match narrow {
            Some(index) => fixed[index] = true,
            None => {
                return parts
                    .iter()
                    .zip(&fixed)
                    .map(|(part, fixed)| if *fixed { part.need() } else { own(part) })
                    .collect();
            }
        }
    }
}

/// About how wide a label is, a little on the safe side: letter widths of Barlow Medium at 15 px. The
/// window also cuts a label that is wider than its part.
fn text_width(text: &str) -> f32 {
    text.chars()
        .map(|letter| match letter {
            ' ' | '.' | 'i' | 'j' | 'l' | 'I' => 4.0,
            '1' | 'f' | 'r' | 't' | '-' => 5.5,
            's' | 'v' | 'x' | 'y' | 'z' => 7.4,
            'm' | 'W' => 13.0,
            'w' | 'M' | 'H' | 'N' | 'U' => 10.7,
            'A'..='Z' => 9.3,
            _ if letter.is_ascii() => 8.3,
            _ => 15.0,
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use kennel_core::{ProjectId, Usage, testing::demo_overview};

    use super::*;

    const GB: u64 = 1 << 30;

    fn machine(used: u64) -> Machine {
        Machine { memory: Usage { used: used * GB, total: 16 * GB }, ..Machine::default() }
    }

    fn group(kind: GroupKind, name: &str, memory: u64) -> AppGroup {
        AppGroup { kind, name: name.into(), memory, cpu: 0.0, processes: 1 }
    }

    fn names(parts: &[MemoryPart]) -> Vec<String> {
        parts.iter().map(|part| format!("{} {}", part.name, part.size)).collect()
    }

    #[test]
    fn shows_the_bar_of_the_drawing() {
        let overview = demo_overview();
        let parts = memory(&overview.groups, &overview.machine, 948.0);
        assert_eq!(
            names(&parts),
            [
                "Chrome 4.1 GB",
                "VS Code 1.9 GB",
                "Slack 1.4 GB",
                "Projects 1.2 GB",
                "Linux and the rest 2.6 GB",
                "Free 4.8 GB",
            ]
        );
        assert_eq!(parts[3].kind, Share::Projects);
        assert!((parts.iter().map(|part| part.part).sum::<f32>() - 1.0).abs() < 0.001);
    }

    #[test]
    fn every_label_fits_whatever_the_width() {
        let mut overview = demo_overview();
        for number in 0..30 {
            let memory = GB >> (number % 7);
            overview.groups.push(group(GroupKind::App, &format!("Some long app {number}"), memory));
        }
        for width in [668.0, 720.0, 948.0, 1548.0] {
            let parts = memory(&overview.groups, &overview.machine, width);
            assert!(parts.len() <= MOST_PARTS, "{parts:?}");
            for part in &parts {
                assert!(part.part * width >= text_width(&part.name), "{width}: {part:?}");
            }
        }
    }

    #[test]
    fn small_apps_join() {
        let groups = [
            group(GroupKind::App, "Chrome", 4 * GB),
            group(GroupKind::App, "Discord", GB / 2),
            group(GroupKind::App, "Files", GB / 2),
            group(GroupKind::App, "Calculator", GB / 2),
            group(GroupKind::System, "Linux and the rest", 3 * GB),
        ];
        let parts = memory(&groups, &machine(9), 948.0);
        assert_eq!(
            names(&parts),
            ["Chrome 4 GB", "Other apps 1.5 GB", "Linux and the rest 3.5 GB", "Free 7 GB"],
            "what no group accounts for belongs to the rest"
        );
    }

    #[test]
    fn one_tiny_app_is_part_of_the_rest() {
        let groups = [
            group(GroupKind::App, "Files", GB / 100),
            group(GroupKind::System, "Linux and the rest", 3 * GB),
        ];
        assert_eq!(names(&memory(&groups, &machine(3), 948.0)).len(), 2);
    }

    #[test]
    fn projects_keep_their_label_when_they_are_small() {
        let groups = [
            group(GroupKind::Project(ProjectId::from_name("a")), "a", GB / 10),
            group(GroupKind::System, "Linux and the rest", 3 * GB),
        ];
        let parts = memory(&groups, &machine(4), 668.0);
        assert_eq!(names(&parts)[0], "Projects 102 MB");
        assert!(parts[0].part * 668.0 >= text_width("Projects"));
    }

    #[test]
    fn a_laptop_that_says_nothing_has_no_bar() {
        assert!(memory(&[], &Machine::default(), 948.0).is_empty());
        assert_eq!(memory(&[], &machine(16), 948.0).len(), 2);
    }
}
