//! The whole answer of every command that only looks.

use std::path::Path;

use kennel_core::{Overview, Stray, words::bytes};

use super::{
    page::{Page, Tone},
    text,
};

const NO_PROJECTS: &str = "No projects yet. Go to the folder of one and run: kennel add";

/// `kennel` alone.
pub fn everything(overview: &Overview, home: &Path, page: &mut Page) {
    page.line_in(&overview.headline.text, Tone::Strong);
    page.gap();
    if overview.projects.is_empty() {
        page.line(NO_PROJECTS);
    }
    text::projects(overview, home, true).write(page);
    // The others are in the list above already.
    let strays: Vec<&Stray> = overview.strays.iter().filter(|stray| stray.saved_as.is_none()).collect();
    if strays.is_empty() {
        return;
    }
    page.gap();
    page.line_in("Outside Kennel", Tone::Quiet);
    text::strays(strays.iter().copied(), overview.taken_at, true).write(page);
    if strays.iter().any(|stray| stray.left_running) {
        page.gap();
        page.line_in("To stop what was left running, run: kennel leftovers --stop", Tone::Quiet);
    }
}

/// `kennel list`
pub fn list(overview: &Overview, home: &Path, page: &mut Page) {
    if overview.projects.is_empty() {
        page.line(NO_PROJECTS);
    }
    text::projects(overview, home, false).write(page);
}

/// `kennel ports`
pub fn ports(overview: &Overview, page: &mut Page) {
    if overview.ports.is_empty() {
        page.line("No port is in use.");
    }
    text::ports(overview).write(page);
}

/// `kennel status`
pub fn status(overview: &Overview, page: &mut Page) {
    page.line_in(&overview.headline.text, Tone::Strong);
    page.gap();
    text::readings(&overview.machine).write(page);
    page.gap();
    page.line_in("Who uses the memory", Tone::Quiet);
    text::groups(overview).write(page);
}

/// `kennel leftovers`
pub fn leftovers(overview: &Overview, page: &mut Page) {
    let leftovers: Vec<&Stray> = overview.strays.iter().filter(|stray| stray.left_running).collect();
    if leftovers.is_empty() {
        page.line("Nothing was left running.");
        return;
    }
    text::strays(leftovers.iter().copied(), overview.taken_at, false).write(page);
    page.gap();
    let memory = bytes(leftovers.iter().map(|stray| stray.memory).sum());
    let (hold, them) = if leftovers.len() == 1 { ("It holds", "it") } else { ("They hold", "them all") };
    page.line(format!("{hold} {memory}. To stop {them}, run: kennel leftovers --stop"));
}

#[cfg(test)]
mod tests {
    use kennel_core::{
        Agent, ExitReason, Holder, HolderKind, Origin, ProjectState,
        testing::{HOME, demo_overview},
    };

    use super::*;
    use crate::output::page::Look;

    fn page(look: Look, write: impl FnOnce(&Overview, &mut Page)) -> String {
        let mut page = Page::new(look);
        write(&demo_overview(), &mut page);
        page.text().to_owned()
    }

    #[test]
    fn shows_everything_that_matters() {
        let text = page(Look::default(), |overview, page| everything(overview, Path::new(HOME), page));
        assert_eq!(
            text,
            "\
All calm. Memory is the one to watch: Chrome holds 4.1 of your 16 GB.

Ledgerly         awake   port 3000  processor 2%  470 MB  for 2 h, npm run dev
Portfolio        asleep  port 5173  processor 0%    3 MB  wakes when you open localhost:5173
PayrollX server  off     port 8080                        npm start

Outside Kennel
debate-lab    left running  port 3001  processor 4%  612 MB  started by Claude Code 3 h ago, npm run dev
IntentLedger  left running  port 4000  processor 0%  148 MB  its terminal is gone, running for 1 day 3 h, npm start

To stop what was left running, run: kennel leftovers --stop
"
        );
    }

    #[test]
    fn shows_projects_without_a_rate_that_one_look_can_not_know() {
        let text = page(Look::default(), |overview, page| list(overview, Path::new(HOME), page));
        assert_eq!(
            text,
            "\
Ledgerly         awake   port 3000  470 MB  for 2 h, npm run dev
Portfolio        asleep  port 5173    3 MB  wakes when you open localhost:5173
PayrollX server  off     port 8080          npm start
"
        );
    }

    #[test]
    fn has_words_for_every_state() {
        let holder = Holder { name: "PostgreSQL".into(), kind: HolderKind::System { stop_command: None } };
        for (state, taken_by, line) in [
            (ProjectState::Off, Some(holder), "off        port 3000  port 3000 is taken by PostgreSQL"),
            (ProjectState::Starting, None, "starting  port 3000  470 MB  npm run dev"),
            (
                ProjectState::Elsewhere(Origin::Agent(Agent::Codex)),
                None,
                "running  port 3000  470 MB  started by Codex 2 h ago, npm run dev",
            ),
            (
                ProjectState::Elsewhere(Origin::Terminal),
                None,
                "running  port 3000  470 MB  in a terminal, npm run dev",
            ),
            (
                ProjectState::Elsewhere(Origin::App("VS Code".into())),
                None,
                "running  port 3000  470 MB  in VS Code, npm run dev",
            ),
            (
                ProjectState::Failed(ExitReason::Code(1)),
                None,
                "failed  port 3000  ended by itself (exit code 1)",
            ),
            (ProjectState::FolderMissing, None, "no folder  port 3000  there is no folder at ~/Dev/ledgerly"),
        ] {
            let mut overview = demo_overview();
            overview.projects.truncate(1);
            overview.projects[0].state = state;
            overview.projects[0].port_taken_by = taken_by;
            let mut page = Page::default();
            list(&overview, Path::new(HOME), &mut page);
            let words = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
            assert_eq!(words(page.text()), format!("Ledgerly {}", words(line)));
        }
    }

    #[test]
    fn a_sleeper_that_listens_on_no_port_is_not_said_to_wake_on_a_visit() {
        let mut overview = demo_overview();
        overview.projects.truncate(1);
        overview.projects[0].state = ProjectState::Asleep;
        overview.projects[0].ports.clear();
        let mut page = Page::default();
        list(&overview, Path::new(HOME), &mut page);
        assert_eq!(page.text(), "Ledgerly  asleep  port 3000  470 MB  npm run dev\n");
    }

    #[test]
    fn shows_every_port() {
        let text = page(Look::default(), ports);
        assert_eq!(
            text.lines().collect::<Vec<_>>(),
            [
                " 631  Printing      system",
                "3000  Ledgerly      project       open to your network",
                "3001  debate-lab    left running  open to your network",
                "4000  IntentLedger  left running",
                "5173  Portfolio     project",
                "5432  PostgreSQL    system",
            ]
        );
    }

    #[test]
    fn shows_the_laptop() {
        let text = page(Look::default(), status);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(
            lines[..13],
            [
                "All calm. Memory is the one to watch: Chrome holds 4.1 of your 16 GB.",
                "",
                "Processor    18% of 8 cores",
                "Memory       11 GB of 16 GB used",
                "Swap         220 MB of 4 GB used",
                "Disk         164 GB of 476 GB free, 1.1 MB/s read, 391 KB/s written",
                "Network      342 KB/s in, 41 KB/s out",
                "Temperature  58 °C",
                "Battery      64%, 2 h 10 min left, 14.2 watts",
                "",
                "Who uses the memory",
                "Chrome              4.1 GB  processor 21%   34 processes",
                "Linux and the rest  2.6 GB   processor 6%  187 processes",
            ]
        );
    }

    #[test]
    fn shows_what_was_left_running() {
        let text = page(Look::default(), leftovers);
        assert!(
            text.ends_with("\n\nThey hold 760 MB. To stop them all, run: kennel leftovers --stop\n"),
            "{text}"
        );
        assert_eq!(text.lines().count(), 4);
        let mut overview = demo_overview();
        overview.strays.clear();
        let mut page = Page::default();
        leftovers(&overview, &mut page);
        assert_eq!(page.text(), "Nothing was left running.\n");
    }

    #[test]
    fn a_first_look_says_how_to_begin() {
        let mut overview = demo_overview();
        overview.projects.clear();
        let mut page = Page::default();
        list(&overview, Path::new(HOME), &mut page);
        assert_eq!(page.text(), "No projects yet. Go to the folder of one and run: kennel add\n");
    }

    #[test]
    fn colours_mean_the_same_as_in_the_window() {
        let look = Look { colours: true, width: None };
        let text = page(look, |overview, page| everything(overview, Path::new(HOME), page));
        for part in
            ["\x1b[32mawake\x1b[0m", "\x1b[38;5;105masleep\x1b[0m", "\x1b[38;5;209mleft running\x1b[0m"]
        {
            assert!(text.contains(part), "{part:?} is missing in {text:?}");
        }
    }

    #[test]
    fn fits_a_narrow_terminal() {
        let narrow = |width| {
            let look = Look { colours: false, width: Some(width) };
            page(look, |overview, page| list(overview, Path::new(HOME), page))
        };
        assert_eq!(
            narrow(60),
            "\
Ledgerly         awake   port 3000  470 MB  for 2 h, npm ru…
Portfolio        asleep  port 5173    3 MB  wakes when you…
PayrollX server  off     port 8080          npm start
"
        );
        // Half a number would be another number.
        assert_eq!(
            narrow(40),
            "\
Ledgerly         awake   port 3000
Portfolio        asleep  port 5173
PayrollX server  off     port 8080
"
        );
    }

    #[test]
    fn foreign_text_stays_in_its_line() {
        let mut overview = demo_overview();
        overview.projects.truncate(1);
        overview.projects[0].project.name = "Shop\x1b[2J\nAll calm".into();
        overview.projects[0].project.command = "npm run dev\u{202e}\r".into();
        overview.strays[0].name = "a\nb".into();
        overview.ports[0].holder.name = "c\td".into();
        let mut page = Page::default();
        everything(&overview, Path::new(HOME), &mut page);
        ports(&overview, &mut page);
        assert!(page.text().chars().all(|c| c == '\n' || !c.is_control()), "{:?}", page.text());
        assert!(page.text().contains("Shop [2J All calm"), "{}", page.text());
    }
}
