//! What fits the text in the search box, and what pressing Enter on it does.

use std::path::Path;

use kennel_core::{
    GroupKind, HolderKind, Overview, Port, PortRow, ProcessKey, ProjectId,
    words::{bytes, one_line, percent},
};

use super::entries;
use crate::{
    messages::Task,
    ui::{Action, Entry},
};

/// More answers than this don't help.
const MOST_ANSWERS: usize = 7;
/// More ports than this are only counted.
const MOST_PORTS_NAMED: usize = 4;

/// One answer.
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    pub title: String,
    pub detail: String,
    pub does: Does,
    /// The project it is about, with only the buttons that belong beside the answer.
    pub project: Option<Entry>,
}

/// What pressing Enter on an answer does.
#[derive(Clone, Debug, PartialEq)]
pub enum Does {
    /// Close this port. `sure` says that the person agreed to stop a program that is not a dev server.
    Close { port: Port, sure: bool },
    /// Ask once more before this port is closed.
    AskAgain(Port),
    /// Stop this dev server.
    StopServer(ProcessKey),
    /// Copy this command, which needs the person's password.
    Copy(String),
    /// Do this to a project.
    Act(ProjectId, Action),
    /// Quit this app, after a question.
    Quit(String),
    /// Put this into the search box.
    Type(String),
    /// Nothing. The answer only tells something.
    Nothing,
}

/// Everything that fits, best first. `asked` is the port for which Enter was pressed once already.
pub fn answers(
    overview: &Overview,
    running: &[Task],
    home: &Path,
    typed: &str,
    asked: Option<Port>,
) -> Vec<Answer> {
    let typed = one_line(typed);
    let typed = typed.trim();
    if typed.is_empty() {
        return Vec::new();
    }
    let search = Search { overview, projects: entries::projects(overview, running, home), asked };
    let mut answers = port_number(typed).map_or_else(Vec::new, |digits| search.by_port(digits));
    answers.extend(search.by_name(typed));
    if answers.is_empty() {
        answers.push(tells(format!("Nothing fits \"{typed}\""), String::new()));
    }
    answers.truncate(MOST_ANSWERS);
    answers
}

/// The digits of a port as people write or copy it: `3000`, `:3000`, `http://localhost:3000/`.
fn port_number(typed: &str) -> Option<&str> {
    let address = typed.trim_start_matches("http://").trim_start_matches("https://").trim_end_matches('/');
    let number = address.rsplit_once(':').map_or(address, |(_, number)| number);
    (!number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())).then_some(number)
}

struct Search<'a> {
    overview: &'a Overview,
    projects: Vec<Entry>,
    asked: Option<Port>,
}

impl Search<'_> {
    fn by_port(&self, digits: &str) -> Vec<Answer> {
        let mut ports: Vec<Port> = self.overview.ports.iter().map(|row| row.port).collect();
        ports.dedup();
        ports.retain(|port| port.to_string().starts_with(digits));
        ports.sort_by_key(|port| (port.to_string() != digits, *port));
        if !ports.is_empty() {
            return ports.into_iter().map(|port| self.close(port)).collect();
        }
        let Ok(port) = digits.parse::<Port>() else {
            return vec![tells("A port is a number between 1 and 65535".to_owned(), String::new())];
        };
        let wanted_by = self.overview.projects.iter().zip(&self.projects);
        let wanted_by = wanted_by.filter(|(view, _)| view.project.port == Some(port));
        let free = tells(format!("Nothing is using port {port}"), String::new());
        std::iter::once(free).chain(wanted_by.map(|(view, entry)| project(&view.project.id, entry))).collect()
    }

    /// How to close a port, and what goes with it.
    fn close(&self, port: Port) -> Answer {
        let on_port = || self.overview.ports.iter().filter(move |row| row.port == port);
        let names = list(on_port().map(|row| one_line(&row.holder.name)));
        let of_system = on_port().find_map(|row| match &row.holder.kind {
            HolderKind::System { stop_command } => Some(stop_command.clone()),
            _ => None,
        });
        match of_system {
            Some(Some(command)) => {
                return Answer {
                    title: format!("Copy: {}", one_line(&command)),
                    detail: format!(
                        "{names} holds port {port} and belongs to the system, so this needs your password"
                    ),
                    does: Does::Copy(command),
                    project: None,
                };
            }
            Some(None) => {
                let why = "It belongs to the system, so Kennel can't close it".to_owned();
                return tells(format!("Port {port} is used by {names}"), why);
            }
            None => {}
        }

        let closes_too = |row: &&PortRow| {
            row.port != port && on_port().any(|holder| holder.holder.kind == row.holder.kind)
        };
        let others: Vec<String> =
            self.overview.ports.iter().filter(closes_too).map(|row| row.port.to_string()).collect();
        let detail = match others.len() {
            0 => format!("Stops {names}"),
            1 => format!("Stops {names}. Port {} closes with it", list(others)),
            _ => format!("Stops {names}. Ports {} close with it", list(others)),
        };
        let is_other_program = on_port().any(|row| matches!(row.holder.kind, HolderKind::App(_)));
        let (title, does) = match (is_other_program, self.asked == Some(port)) {
            (false, _) => (format!("Close port {port}"), Does::Close { port, sure: false }),
            (true, false) => (format!("Close port {port}"), Does::AskAgain(port)),
            (true, true) => (format!("Press Enter again to stop {names}"), Does::Close { port, sure: true }),
        };
        Answer { title, detail, does, project: None }
    }

    /// Projects, then dev servers, then other programs. Names that begin with the text come first.
    fn by_name(&self, typed: &str) -> Vec<Answer> {
        let typed = typed.to_lowercase();
        let mut found: Vec<(bool, Answer)> = Vec::new();
        let mut consider = |names: &[&str], answer: &dyn Fn() -> Answer| {
            let names = names.iter().map(|name| name.to_lowercase());
            let places: Vec<usize> = names.filter_map(|name| name.find(&typed)).collect();
            if !places.is_empty() {
                found.push((!places.contains(&0), answer()));
            }
        };

        for (view, entry) in self.overview.projects.iter().zip(&self.projects) {
            consider(&[&entry.name], &|| project(&view.project.id, entry));
        }
        for stray in self.overview.strays.iter().filter(|stray| stray.saved_as.is_none()) {
            consider(&[&stray.name], &|| {
                let entry = entries::dev_server(stray, &[], self.overview.taken_at);
                Answer {
                    title: format!("Stop {}", entry.name),
                    detail: format!(
                        "{}{}. Port {}, {} of memory",
                        entry.lead, entry.rest, entry.port, entry.memory
                    ),
                    does: Does::StopServer(stray.key),
                    project: None,
                }
            });
        }
        let mut seen: Vec<&str> = Vec::new();
        for row in &self.overview.ports {
            let name = row.holder.name.as_str();
            let is_program = matches!(row.holder.kind, HolderKind::App(_) | HolderKind::System { .. });
            if is_program && !seen.contains(&name) {
                consider(&[name, row.label.as_deref().unwrap_or_default()], &|| self.program(name));
                seen.push(name);
            }
        }
        for group in &self.overview.groups {
            if matches!(group.kind, GroupKind::App | GroupKind::System)
                && !seen.contains(&group.name.as_str())
            {
                consider(&[&group.name], &|| {
                    let program = self.program(&group.name);
                    if group.kind != GroupKind::App || program.does != Does::Nothing {
                        return program;
                    }
                    let title = format!("Quit {}", program.title);
                    Answer { title, does: Does::Quit(group.name.clone()), ..program }
                });
            }
        }
        found.sort_by_key(|(inside, _)| *inside);
        found.into_iter().map(|(_, answer)| answer).collect()
    }

    /// What a program holds and uses.
    fn program(&self, name: &str) -> Answer {
        let rows = self.overview.ports.iter().filter(|row| row.holder.name == name);
        let ports: Vec<Port> = rows.map(|row| row.port).collect();
        let holds = match ports.len() {
            0 => None,
            1 => Some(format!("Holds port {}", list(&ports))),
            _ => Some(format!("Holds ports {}", list(&ports))),
        };
        let uses = self
            .overview
            .groups
            .iter()
            .find(|group| group.name == name)
            .map(|group| format!("{} of memory, processor {}", bytes(group.memory), percent(group.cpu)));
        let detail: Vec<String> = holds.into_iter().chain(uses).collect();
        Answer {
            title: one_line(name),
            detail: detail.join(". "),
            does: ports.first().map_or(Does::Nothing, |port| Does::Type(port.to_string())),
            project: None,
        }
    }
}

/// A project with its main action, and its other buttons beside it.
fn project(id: &ProjectId, entry: &Entry) -> Answer {
    let detail = format!("{}{}", entry.lead, entry.rest);
    let beside = |entry: Entry| Entry { can_edit: false, ..entry };
    let entry = entry.clone();
    let (verb, action, entry) = if entry.busy {
        return Answer { title: entry.name.into(), detail, does: Does::Nothing, project: None };
    } else if entry.can_start {
        ("Start", Action::Start, Entry { can_start: false, ..entry })
    } else if entry.can_wake {
        ("Wake", Action::Wake, Entry { can_wake: false, ..entry })
    } else if entry.can_open {
        ("Open", Action::Open, Entry { can_open: false, ..entry })
    } else if entry.can_sleep {
        ("Sleep", Action::Sleep, Entry { can_sleep: false, ..entry })
    } else if entry.can_stop {
        ("Stop", Action::Stop, Entry { can_stop: false, ..entry })
    } else {
        ("Edit", Action::Edit, entry)
    };
    Answer {
        title: format!("{verb} {}", entry.name),
        detail,
        does: Does::Act(id.clone(), action),
        project: Some(beside(entry)),
    }
}

/// An answer that only tells something.
fn tells(title: String, detail: String) -> Answer {
    Answer { title, detail, does: Does::Nothing, project: None }
}

/// `3000`, `3000 and 3001`, `3000, 3001 and 3002`, `3000, 3001, 3002, 3003 and 2 more`.
fn list<T: ToString>(items: impl IntoIterator<Item = T>) -> String {
    let mut items: Vec<String> = items.into_iter().map(|item| item.to_string()).collect();
    if items.len() > MOST_PORTS_NAMED + 1 {
        let more = items.len() - MOST_PORTS_NAMED;
        items.truncate(MOST_PORTS_NAMED);
        items.push(format!("{more} more"));
    }
    match items.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        Some((only, _)) => only.clone(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use kennel_core::{
        AppGroup, Holder, ProjectState, Reach,
        testing::{HOME, demo_overview, port},
    };

    use super::*;

    fn search(overview: &Overview, typed: &str) -> Vec<Answer> {
        answers(overview, &[], Path::new(HOME), typed, None)
    }

    fn titles(typed: &str) -> Vec<String> {
        search(&demo_overview(), typed).into_iter().map(|answer| answer.title).collect()
    }

    fn row(number: u16, name: &str, kind: HolderKind) -> PortRow {
        PortRow {
            port: port(number),
            reach: Reach::ThisLaptop,
            holder: Holder { name: name.into(), kind },
            label: None,
        }
    }

    fn with_discord() -> Overview {
        let key = ProcessKey { pid: 60, start_ticks: 1 };
        let mut overview = demo_overview();
        overview.ports.push(row(6463, "Discord", HolderKind::App(key)));
        overview.groups.push(AppGroup {
            kind: GroupKind::App,
            name: "Discord".into(),
            memory: 480 << 20,
            cpu: 1.0,
            processes: 9,
        });
        overview
    }

    #[test]
    fn nothing_typed_has_no_answers() {
        assert_eq!(titles(""), [""; 0]);
        assert_eq!(titles("  "), [""; 0]);
    }

    #[test]
    fn a_number_finds_the_ports_that_begin_with_it_and_the_exact_one_first() {
        assert_eq!(titles("30"), ["Close port 3000", "Close port 3001"]);
        assert_eq!(titles(":3001"), ["Close port 3001"]);
        let mut overview = demo_overview();
        overview.ports.insert(0, row(300, "x", overview.ports[2].holder.kind.clone()));
        let titles: Vec<_> = search(&overview, "300").into_iter().map(|answer| answer.title).collect();
        assert_eq!(titles, ["Close port 300", "Close port 3000", "Close port 3001"]);
    }

    #[test]
    fn says_who_holds_a_port_and_what_closes_with_it() {
        let mut overview = demo_overview();
        let answer = search(&overview, "3000").remove(0);
        assert_eq!(answer.detail, "Stops Ledgerly");
        assert_eq!(answer.does, Does::Close { port: port(3000), sure: false });

        let kind = overview.ports[1].holder.kind.clone();
        overview.ports.push(row(9229, "Ledgerly", kind.clone()));
        assert_eq!(search(&overview, "3000")[0].detail, "Stops Ledgerly. Port 9229 closes with it");
        overview.ports.push(row(9230, "Ledgerly", kind));
        assert_eq!(search(&overview, "3000")[0].detail, "Stops Ledgerly. Ports 9229 and 9230 close with it");
        overview.ports.push(row(3000, "debate-lab", overview.ports[2].holder.kind.clone()));
        let detail = &search(&overview, "3000")[0].detail;
        assert_eq!(detail, "Stops Ledgerly and debate-lab. Ports 3001, 9229 and 9230 close with it");
    }

    #[test]
    fn understands_an_address() {
        for typed in ["localhost:3000", "http://localhost:3000/", "127.0.0.1:3000", " :3000"] {
            assert_eq!(titles(typed), ["Close port 3000"], "{typed}");
        }
    }

    #[test]
    fn asks_once_more_before_it_stops_another_program() {
        let overview = with_discord();
        let first = search(&overview, "6463").remove(0);
        assert_eq!((first.title.as_str(), first.detail.as_str()), ("Close port 6463", "Stops Discord"));
        assert_eq!(first.does, Does::AskAgain(port(6463)));

        let second = answers(&overview, &[], Path::new(HOME), "6463", Some(port(6463))).remove(0);
        assert_eq!(second.title, "Press Enter again to stop Discord");
        assert_eq!(second.does, Does::Close { port: port(6463), sure: true });
    }

    #[test]
    fn a_port_of_the_system_offers_the_command() {
        let answer = search(&demo_overview(), "5432").remove(0);
        assert_eq!(answer.title, "Copy: sudo systemctl stop postgresql");
        assert_eq!(
            answer.detail,
            "PostgreSQL holds port 5432 and belongs to the system, so this needs your password"
        );
        assert_eq!(answer.does, Does::Copy("sudo systemctl stop postgresql".into()));

        let mut overview = demo_overview();
        overview.ports = vec![row(53, "dnsmasq", HolderKind::System { stop_command: None })];
        let answer = search(&overview, "53").remove(0);
        assert_eq!(answer.title, "Port 53 is used by dnsmasq");
        assert_eq!(answer.detail, "It belongs to the system, so Kennel can't close it");
        assert_eq!(answer.does, Does::Nothing);
    }

    #[test]
    fn says_that_a_port_is_free_and_which_project_wants_it() {
        let answers = search(&demo_overview(), "8080");
        assert_eq!(answers[0].title, "Nothing is using port 8080");
        assert_eq!(answers[1].title, "Start PayrollX server");
        assert_eq!(titles("4321"), ["Nothing is using port 4321"]);
        assert_eq!(titles("9"), ["Nothing is using port 9"]);
        assert_eq!(titles("70000"), ["A port is a number between 1 and 65535"]);
        assert_eq!(titles("0"), ["A port is a number between 1 and 65535"]);
    }

    #[test]
    fn a_project_offers_its_main_action_first() {
        let answers = search(&demo_overview(), "ledg");
        assert_eq!(answers[0].title, "Open Ledgerly");
        assert_eq!(answers[0].detail, "Awake for 2 h, npm run dev");
        assert_eq!(answers[0].does, Does::Act(ProjectId::from_name("Ledgerly"), Action::Open));
        let beside = answers[0].project.as_ref().unwrap();
        assert!(
            !beside.can_open && beside.can_sleep && beside.can_stop,
            "the main action is not beside itself"
        );

        assert_eq!(titles("PORTF")[0], "Wake Portfolio");
        assert_eq!(titles("payroll")[0], "Start PayrollX server");
    }

    #[test]
    fn every_state_has_a_main_action() {
        let mut overview = demo_overview();
        overview.projects.truncate(1);
        for (state, has_port, title) in [
            (ProjectState::Starting, true, "Stop Ledgerly"),
            (ProjectState::Awake, false, "Sleep Ledgerly"),
            (ProjectState::FolderMissing, true, "Edit Ledgerly"),
        ] {
            let view = &mut overview.projects[0];
            view.state = state;
            if !has_port {
                view.ports.clear();
                view.project.port = None;
            }
            assert_eq!(search(&overview, "ledgerly")[0].title, title);
        }
    }

    #[test]
    fn a_dev_server_and_a_program_are_found_by_name() {
        let server = search(&demo_overview(), "debate").remove(0);
        assert_eq!(server.title, "Stop debate-lab");
        assert_eq!(server.detail, "Started by Claude Code 3 h ago. Port 3001, 612 MB of memory");
        assert_eq!(server.does, Does::StopServer(demo_overview().strays[0].key));

        let answer = search(&with_discord(), "disc").remove(0);
        assert_eq!(answer.title, "Discord");
        assert_eq!(answer.detail, "Holds port 6463. 480 MB of memory, processor 1%");
        assert_eq!(answer.does, Does::Type("6463".into()));

        let answer = search(&demo_overview(), "chrome").remove(0);
        assert_eq!(
            (answer.title.as_str(), answer.detail.as_str()),
            ("Quit Chrome", "4.1 GB of memory, processor 21%")
        );
        assert_eq!(answer.does, Does::Quit("Chrome".into()));
        assert_eq!(search(&demo_overview(), "linux")[0].does, Does::Nothing);

        let answer = search(&demo_overview(), "postgres").remove(0);
        assert_eq!((answer.title.as_str(), answer.detail.as_str()), ("PostgreSQL", "Holds port 5432"));
    }

    #[test]
    fn finds_the_name_that_was_saved_for_a_port() {
        let mut overview = demo_overview();
        overview.ports[5].label = Some("shop database".into());
        assert_eq!(search(&overview, "database")[0].title, "PostgreSQL");
    }

    #[test]
    fn a_project_that_is_busy_offers_nothing() {
        let task = Task::Sleep(ProjectId::from_name("Ledgerly"));
        let answer = answers(&demo_overview(), &[task], Path::new(HOME), "ledgerly", None).remove(0);
        assert_eq!((answer.title.as_str(), answer.detail.as_str()), ("Ledgerly", "Falling asleep…"));
        assert_eq!((answer.does, answer.project), (Does::Nothing, None));
    }

    #[test]
    fn counts_what_is_too_long_to_name() {
        assert_eq!(list([1, 2, 3, 4, 5]), "1, 2, 3, 4 and 5");
        assert_eq!(list([1, 2, 3, 4, 5, 6]), "1, 2, 3, 4 and 2 more");
    }

    #[test]
    fn names_that_begin_with_the_text_come_first() {
        let mut overview = demo_overview();
        overview.projects[0].project.name = "My portfolio notes".into();
        assert_eq!(search(&overview, "port")[0].title, "Wake Portfolio");
    }

    #[test]
    fn says_when_nothing_fits_and_never_shows_more_than_seven() {
        let answer = search(&demo_overview(), " xyz ").remove(0);
        assert_eq!((answer.title.as_str(), answer.does), ("Nothing fits \"xyz\"", Does::Nothing));

        let mut overview = demo_overview();
        let kind = overview.ports[1].holder.kind.clone();
        overview.ports.extend((3100..3150).map(|number| row(number, "x", kind.clone())));
        assert_eq!(search(&overview, "3").len(), MOST_ANSWERS);
    }
}
