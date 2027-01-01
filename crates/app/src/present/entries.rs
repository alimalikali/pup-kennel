//! One line per project and per dev server.

use std::{path::Path, time::SystemTime};

use kennel_core::{
    Origin, Overview, ProcessKey, ProjectState, ProjectView, Stray,
    traits::Stop,
    words::{ago, bytes, duration, exit_reason, one_line, percent},
};

use super::log::last_lines;
use crate::{
    messages::Task,
    ui::{Entry, Metal, Opened, Tone},
};

/// Lines of the output that an open row shows.
const LINES: usize = 12;

/// The saved projects.
pub fn projects(overview: &Overview, running: &[Task], home: &Path) -> Vec<Entry> {
    overview.projects.iter().map(|view| project(view, running, home, overview.taken_at)).collect()
}

/// What a project shows below its line while its row is open.
pub fn opened(view: &ProjectView, running: &[Task], log: &[String]) -> Opened {
    let is_elsewhere = matches!(view.state, ProjectState::Elsewhere(_));
    let runs = matches!(view.state, ProjectState::Starting | ProjectState::Awake | ProjectState::Asleep);
    // The lines of an earlier run would look like those of the one that runs now.
    let output = if is_elsewhere { String::new() } else { last_lines(log, LINES) };
    Opened {
        key: view.project.id.as_str().into(),
        prints_here: !is_elsewhere,
        note: match (is_elsewhere, runs) {
            (true, _) => "Kennel didn't start it, so its output is where it was started",
            (false, true) => "It hasn't printed anything yet",
            (false, false) => "It prints here while it runs",
        }
        .into(),
        can_restart: runs,
        can_force_stop: runs || is_elsewhere,
        // The line itself has this button when the folder is gone.
        can_edit: view.state != ProjectState::FolderMissing,
        can_open_folder: view.state != ProjectState::FolderMissing,
        can_open_log: !output.is_empty(),
        busy: is_busy(view, running),
        force_works: tasks_of(view, running).all(|task| {
            matches!(task, Task::Stop { how: Stop::Gently, .. } | Task::ClosePort { .. })
                || is_coming_up(view, task)
        }),
        output: output.into(),
    }
}

/// Dev servers outside Kennel that are not saved as a project.
pub fn strays<'a>(strays: impl Iterator<Item = &'a Stray>, running: &[Task], now: SystemTime) -> Vec<Entry> {
    strays.map(|stray| dev_server(stray, running, now)).collect()
}

/// How the window names a dev server when it asks for something to be done to it.
pub fn stray_key(key: ProcessKey) -> String {
    format!("{}-{}", key.pid, key.start_ticks)
}

/// A path for people, with `~` for the home folder.
pub fn folder(path: &Path, home: &Path) -> String {
    let text = match path.strip_prefix(home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    };
    one_line(&text)
}

fn project(view: &ProjectView, running: &[Task], home: &Path, now: SystemTime) -> Entry {
    let project = &view.project;
    let port = view.ports.first().copied().or(project.port);
    let command = one_line(&project.command);
    let with_command = |lead: &str| (lead.to_owned(), format!(", {command}"));

    let (metal, tone, (lead, rest)) = match &view.state {
        ProjectState::Off => {
            let line = match (&view.port_taken_by, project.port) {
                (Some(holder), Some(port)) => {
                    ("Off".to_owned(), format!(". Port {port} is taken by {}", one_line(&holder.name)))
                }
                _ => with_command("Off"),
            };
            (Metal::Off, Tone::Quiet, line)
        }
        ProjectState::Starting => (Metal::Starting, Tone::Awake, with_command("Starting")),
        ProjectState::Awake => {
            let line = ("Awake".to_owned(), format!("{}, {command}", for_how_long(view.since, now)));
            (Metal::Project, Tone::Awake, line)
        }
        ProjectState::Asleep => {
            // Only a port that it holds wakes it, not the saved one.
            let line = match view.ports.first() {
                Some(port) => ("Asleep".to_owned(), format!(", wakes when you open localhost:{port}")),
                None => with_command("Asleep"),
            };
            (Metal::Asleep, Tone::Asleep, line)
        }
        ProjectState::Elsewhere(origin) => {
            (Metal::Project, Tone::Awake, started_elsewhere(origin, view.since, now, &command))
        }
        ProjectState::Failed(reason) => {
            let text = format!("Ended by itself ({})", one_line(&exit_reason(reason)));
            (Metal::Off, Tone::Warning, (text, String::new()))
        }
        ProjectState::FolderMissing => {
            let text = format!("There is no folder at {}", folder(&project.dir, home));
            (Metal::Off, Tone::Warning, (text, String::new()))
        }
    };

    let is_off = matches!(view.state, ProjectState::Off | ProjectState::Failed(_));
    let is_awake = view.state == ProjectState::Awake;
    let runs = !is_off && view.state != ProjectState::FolderMissing;
    let entry = Entry {
        key: project.id.as_str().into(),
        port: port.map_or_else(|| "–".into(), |port| port.to_string().into()),
        metal,
        name: one_line(&project.name).into(),
        lead: lead.into(),
        tone,
        rest: rest.into(),
        can_start: is_off,
        can_wake: view.state == ProjectState::Asleep,
        can_open: port.is_some() && (is_awake || matches!(view.state, ProjectState::Elsewhere(_))),
        can_sleep: is_awake && project.can_sleep(),
        can_edit: view.state == ProjectState::FolderMissing,
        can_stop: runs,
        ..Entry::default()
    };
    let entry = if runs { with_numbers(entry, view.memory, view.cpu) } else { entry };
    let entry = busy_with(entry, tasks_of(view, running).find_map(doing));
    Entry { busy: is_busy(view, running), ..entry }
}

/// What is being done to a project.
fn tasks_of<'a>(view: &'a ProjectView, running: &'a [Task]) -> impl Iterator<Item = &'a Task> {
    running.iter().filter(|task| match task {
        Task::ClosePort { port, .. } => view.ports.contains(port),
        task => task.project() == Some(&view.project.id) && doing(task).is_some(),
    })
}

fn doing(task: &Task) -> Option<&'static str> {
    match task {
        Task::Start { .. } => Some("Starting…"),
        Task::Stop { .. } | Task::ClosePort { .. } => Some("Stopping…"),
        Task::Restart(_) => Some("Restarting…"),
        Task::Sleep(_) => Some("Falling asleep…"),
        Task::Wake(_) => Some("Waking…"),
        Task::StopStrays(_)
        | Task::QuitApp { .. }
        | Task::SwitchStartup { .. }
        | Task::Add(_)
        | Task::Update(..)
        | Task::Remove(_) => None,
    }
}

/// Whether the buttons are off, because something is being done.
fn is_busy(view: &ProjectView, running: &[Task]) -> bool {
    tasks_of(view, running).any(|task| !is_coming_up(view, task))
}

/// Whether a project runs and its start only waits for it to listen. That may take long, or for ever.
fn is_coming_up(view: &ProjectView, task: &Task) -> bool {
    view.state == ProjectState::Starting && matches!(task, Task::Start { .. } | Task::Restart(_))
}

/// One dev server outside Kennel.
pub fn dev_server(stray: &Stray, running: &[Task], now: SystemTime) -> Entry {
    let command = one_line(&stray.command);
    let (lead, rest) = match &stray.origin {
        Origin::Unknown if stray.left_running => {
            ("Its terminal is gone".to_owned(), running_since(stray.since, now))
        }
        origin => started_elsewhere(origin, Some(stray.since), now, &command),
    };
    let entry = Entry {
        key: stray_key(stray.key).into(),
        port: stray.ports.first().map_or_else(|| "–".into(), |port| port.to_string().into()),
        metal: if stray.left_running { Metal::Stray } else { Metal::Elsewhere },
        name: one_line(&stray.name).into(),
        lead: lead.into(),
        tone: if stray.left_running { Tone::Warning } else { Tone::Quiet },
        rest: rest.into(),
        can_save: true,
        can_stop: true,
        ..Entry::default()
    };
    let is_being_stopped = running.iter().any(|task| match task {
        Task::StopStrays(keys) => keys.contains(&stray.key),
        Task::ClosePort { port, .. } => stray.ports.contains(port),
        _ => false,
    });
    busy_with(with_numbers(entry, stray.memory, stray.cpu), is_being_stopped.then_some("Stopping…"))
}

/// The two parts of the state line of something that Kennel did not start.
fn started_elsewhere(
    origin: &Origin,
    since: Option<SystemTime>,
    now: SystemTime,
    command: &str,
) -> (String, String) {
    let place = match origin {
        Origin::Agent(agent) => {
            let when = since.map_or_else(String::new, |since| format!(" {}", ago(since, now)));
            return (format!("Started by {agent}"), when);
        }
        Origin::Terminal => "in a terminal".to_owned(),
        Origin::App(name) => format!("in {}", one_line(name)),
        Origin::Unknown => "outside Kennel".to_owned(),
    };
    (format!("Running {place}"), format!(", {command}"))
}

/// ` for 2 h`, or nothing during the first minute, so that no seconds tick by.
fn for_how_long(since: Option<SystemTime>, now: SystemTime) -> String {
    match since.and_then(|since| now.duration_since(since).ok()) {
        Some(time) if time.as_secs() >= 60 => format!(" for {}", duration(time)),
        _ => String::new(),
    }
}

fn running_since(since: SystemTime, now: SystemTime) -> String {
    match ago(since, now).as_str() {
        "yesterday" => ", running since yesterday".to_owned(),
        _ => format!(", running{}", for_how_long(Some(since), now)),
    }
}

fn with_numbers(entry: Entry, memory: u64, cpu: f32) -> Entry {
    Entry { memory: bytes(memory).into(), processor: format!("processor {}", percent(cpu)).into(), ..entry }
}

fn busy_with(entry: Entry, doing: Option<&str>) -> Entry {
    match doing {
        Some(text) => Entry { lead: text.into(), rest: "".into(), tone: Tone::Quiet, busy: true, ..entry },
        None => entry,
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use kennel_core::{
        Agent, ExitReason, Holder, HolderKind,
        testing::{HOME, demo_overview, port, project, sample_time},
    };

    use super::*;

    fn entries(overview: &Overview, running: &[Task]) -> Vec<Entry> {
        projects(overview, running, Path::new(HOME))
    }

    fn with_state(state: ProjectState) -> (Overview, ProjectView) {
        let mut overview = demo_overview();
        overview.projects.truncate(1);
        overview.projects[0].state = state;
        let view = overview.projects[0].clone();
        (overview, view)
    }

    fn entry(state: ProjectState) -> Entry {
        entries(&with_state(state).0, &[]).remove(0)
    }

    fn line(entry: &Entry) -> String {
        format!("{}{}", entry.lead, entry.rest)
    }

    fn buttons(entry: &Entry) -> Vec<&'static str> {
        [
            (entry.can_start, "Start"),
            (entry.can_wake, "Wake"),
            (entry.can_open, "Open"),
            (entry.can_sleep, "Sleep"),
            (entry.can_edit, "Edit"),
            (entry.can_save, "Save as project"),
            (entry.can_stop, "Stop"),
        ]
        .into_iter()
        .filter_map(|(shown, name)| shown.then_some(name))
        .collect()
    }

    #[test]
    fn shows_the_projects_of_the_drawing() {
        let entries = entries(&demo_overview(), &[]);

        let [ledgerly, portfolio, payrollx] = entries.as_slice() else { panic!("{entries:?}") };
        assert_eq!((ledgerly.port.as_str(), ledgerly.metal), ("3000", Metal::Project));
        assert_eq!((ledgerly.lead.as_str(), ledgerly.tone), ("Awake", Tone::Awake));
        assert_eq!(ledgerly.rest, " for 2 h, npm run dev");
        assert_eq!((ledgerly.memory.as_str(), ledgerly.processor.as_str()), ("470 MB", "processor 2%"));
        assert_eq!(buttons(ledgerly), ["Open", "Sleep", "Stop"]);

        assert_eq!((portfolio.port.as_str(), portfolio.metal), ("5173", Metal::Asleep));
        assert_eq!(line(portfolio), "Asleep, wakes when you open localhost:5173");
        assert_eq!((portfolio.lead.as_str(), portfolio.tone), ("Asleep", Tone::Asleep));
        assert_eq!((portfolio.memory.as_str(), portfolio.processor.as_str()), ("3 MB", "processor 0%"));
        assert_eq!(buttons(portfolio), ["Wake", "Stop"]);

        assert_eq!((payrollx.port.as_str(), payrollx.metal), ("8080", Metal::Off));
        assert_eq!((line(payrollx).as_str(), payrollx.tone), ("Off, npm start", Tone::Quiet));
        assert_eq!((payrollx.memory.as_str(), payrollx.processor.as_str()), ("", ""));
        assert_eq!(buttons(payrollx), ["Start"]);
    }

    #[test]
    fn an_open_row_shows_the_output_and_the_buttons_that_fit_the_state() {
        let names = |opened: &Opened| {
            [
                (opened.can_restart, "Restart"),
                (opened.can_force_stop, "Force stop"),
                (opened.can_edit, "Edit"),
                (opened.can_open_folder, "Open folder"),
                (opened.can_open_log, "Open log"),
            ]
            .into_iter()
            .filter_map(|(shown, name)| shown.then_some(name))
            .collect::<Vec<_>>()
            .join(", ")
        };
        let log: Vec<String> = (1..=20).map(|line| format!("  line {line}")).collect();
        let open = |state| opened(&with_state(state).1, &[], &log);

        let awake = open(ProjectState::Awake);
        assert_eq!(awake.output.lines().count(), LINES);
        assert!(awake.output.ends_with("\n  line 20"));
        assert_eq!(names(&awake), "Restart, Force stop, Edit, Open folder, Open log");
        assert_eq!(names(&open(ProjectState::Off)), "Edit, Open folder, Open log");
        assert_eq!(names(&open(ProjectState::FolderMissing)), "Open log");

        let elsewhere = open(ProjectState::Elsewhere(Origin::Terminal));
        assert_eq!(
            (elsewhere.output.as_str(), names(&elsewhere).as_str()),
            ("", "Force stop, Edit, Open folder")
        );

        let (_, view) = with_state(ProjectState::Awake);
        let silent = opened(&view, &[Task::Restart(view.project.id.clone())], &[]);
        assert_eq!(silent.note, "It hasn't printed anything yet");
        assert!(silent.busy && !silent.can_open_log);
    }

    #[test]
    fn has_words_and_buttons_for_every_state() {
        let failed = entry(ProjectState::Failed(ExitReason::Code(1)));
        assert_eq!((line(&failed).as_str(), failed.tone), ("Ended by itself (exit code 1)", Tone::Warning));
        assert_eq!(buttons(&failed), ["Start"]);

        let missing = entry(ProjectState::FolderMissing);
        let expected = ("There is no folder at ~/Dev/ledgerly", Tone::Warning);
        assert_eq!((line(&missing).as_str(), missing.tone), expected);
        assert_eq!(buttons(&missing), ["Edit"]);

        let starting = entry(ProjectState::Starting);
        assert_eq!((line(&starting).as_str(), starting.metal), ("Starting, npm run dev", Metal::Starting));
        assert_eq!(buttons(&starting), ["Stop"]);

        for (origin, text) in [
            (Origin::Terminal, "Running in a terminal, npm run dev"),
            (Origin::App("VS Code".into()), "Running in VS Code, npm run dev"),
            (Origin::Agent(Agent::ClaudeCode), "Started by Claude Code 2 h ago"),
            (Origin::Unknown, "Running outside Kennel, npm run dev"),
        ] {
            let elsewhere = entry(ProjectState::Elsewhere(origin));
            assert_eq!(line(&elsewhere), text);
            assert_eq!(buttons(&elsewhere), ["Open", "Stop"], "{text}");
        }
    }

    #[test]
    fn says_who_took_the_port_of_a_project_that_is_off() {
        let (mut overview, _) = with_state(ProjectState::Off);
        overview.projects[0].port_taken_by =
            Some(Holder { name: "debate-lab".into(), kind: HolderKind::Stray(overview.strays[0].key) });

        let entry = entries(&overview, &[]).remove(0);

        assert_eq!(line(&entry), "Off. Port 3000 is taken by debate-lab");
        assert_eq!(buttons(&entry), ["Start"]);
    }

    #[test]
    fn offers_only_what_a_project_can_do() {
        let (mut containers, _) = with_state(ProjectState::Awake);
        containers.projects[0].project.command = "docker compose up".into();
        assert_eq!(buttons(&entries(&containers, &[])[0]), ["Open", "Stop"]);

        let (mut portless, _) = with_state(ProjectState::Awake);
        portless.projects[0].project.port = None;
        portless.projects[0].ports.clear();
        let entry = entries(&portless, &[]).remove(0);
        assert_eq!((entry.port.as_str(), buttons(&entry)), ("–", vec!["Sleep", "Stop"]));

        portless.projects[0].state = ProjectState::Asleep;
        assert_eq!(line(&entries(&portless, &[])[0]), "Asleep, npm run dev");
        portless.projects[0].project.port = Some(port(3000));
        assert_eq!(line(&entries(&portless, &[])[0]), "Asleep, npm run dev", "it listens nowhere");
    }

    #[test]
    fn shows_the_port_that_is_really_open() {
        let (mut overview, _) = with_state(ProjectState::Awake);
        overview.projects[0].ports = vec![port(3005), port(9229)];
        assert_eq!(entries(&overview, &[])[0].port, "3005");
    }

    #[test]
    fn does_not_count_the_first_seconds() {
        let (mut overview, _) = with_state(ProjectState::Awake);
        overview.projects[0].since = Some(sample_time() - Duration::from_secs(59));
        assert_eq!(line(&entries(&overview, &[])[0]), "Awake, npm run dev");
        overview.projects[0].since = None;
        assert_eq!(line(&entries(&overview, &[])[0]), "Awake, npm run dev");
    }

    #[test]
    fn says_what_is_being_done_and_turns_the_buttons_off() {
        let overview = demo_overview();
        let id = overview.projects[0].project.id.clone();
        for (task, text) in [
            (Task::Start { id: id.clone(), take_port: false }, "Starting…"),
            (Task::Stop { id: id.clone(), how: Stop::Gently }, "Stopping…"),
            (Task::Restart(id.clone()), "Restarting…"),
            (Task::Sleep(id.clone()), "Falling asleep…"),
            (Task::Wake(id.clone()), "Waking…"),
            (Task::ClosePort { port: port(3000), sure: false }, "Stopping…"),
        ] {
            let entries = entries(&overview, std::slice::from_ref(&task));
            assert_eq!((line(&entries[0]).as_str(), entries[0].busy), (text, true), "{task:?}");
            assert!(!entries[1].busy, "{task:?} is about another project");
        }
    }

    #[test]
    fn a_project_that_takes_long_to_come_up_can_be_stopped() {
        let (overview, view) = with_state(ProjectState::Starting);
        let id = view.project.id.clone();
        for task in [Task::Start { id: id.clone(), take_port: false }, Task::Restart(id.clone())] {
            let entry = entries(&overview, std::slice::from_ref(&task)).remove(0);
            assert!(line(&entry).ends_with("tarting…") && !entry.busy);
            assert_eq!(buttons(&entry), ["Stop"]);
            assert!(!opened(&view, &[task], &[]).busy);
        }
        let stop = Task::Stop { id, how: Stop::Gently };
        assert!(entries(&overview, std::slice::from_ref(&stop))[0].busy);
    }

    #[test]
    fn force_is_left_when_a_project_does_not_stop() {
        let (_, view) = with_state(ProjectState::Awake);
        let stop = |how| Task::Stop { id: view.project.id.clone(), how };
        let is_forceful = |tasks: &[Task]| {
            let opened = opened(&view, tasks, &[]);
            assert_eq!(opened.busy, !tasks.is_empty());
            opened.force_works
        };
        assert!(is_forceful(&[]));
        assert!(is_forceful(&[stop(Stop::Gently)]));
        assert!(is_forceful(&[Task::ClosePort { port: port(3000), sure: false }]));
        assert!(!is_forceful(&[stop(Stop::Gently), stop(Stop::Now)]));
        assert!(!is_forceful(&[Task::Restart(view.project.id.clone())]));
    }

    #[test]
    fn shows_dev_servers_that_were_left_running() {
        let overview = demo_overview();
        let entries = strays(overview.strays.iter(), &[], sample_time());

        let [debate, intent] = entries.as_slice() else { panic!("{entries:?}") };
        assert_eq!((debate.port.as_str(), debate.metal, debate.tone), ("3001", Metal::Stray, Tone::Warning));
        assert_eq!((debate.lead.as_str(), debate.rest.as_str()), ("Started by Claude Code", " 3 h ago"));
        assert_eq!((debate.memory.as_str(), debate.processor.as_str()), ("612 MB", "processor 4%"));
        assert_eq!(buttons(debate), ["Save as project", "Stop"]);
        assert_eq!(
            (intent.lead.as_str(), intent.rest.as_str()),
            ("Its terminal is gone", ", running since yesterday")
        );
    }

    #[test]
    fn says_how_long_a_lost_server_runs() {
        let mut stray = demo_overview().strays.remove(1);
        for (hours, text) in
            [(3, ", running for 3 h"), (30, ", running since yesterday"), (80, ", running for 3 days")]
        {
            stray.since = sample_time() - Duration::from_secs(hours * 3600);
            assert_eq!(strays(std::iter::once(&stray), &[], sample_time())[0].rest, text);
        }
    }

    #[test]
    fn keeps_other_dev_servers_quiet() {
        let mut stray = demo_overview().strays.remove(0);
        stray.left_running = false;
        stray.origin = Origin::Terminal;

        let entry = strays(std::iter::once(&stray), &[], sample_time()).remove(0);

        assert_eq!((entry.metal, entry.tone), (Metal::Elsewhere, Tone::Quiet));
        assert_eq!(line(&entry), "Running in a terminal, npm run dev");
    }

    #[test]
    fn says_that_a_dev_server_is_being_stopped() {
        let overview = demo_overview();
        let (first, second) = (overview.strays[0].key, overview.strays[1].key);
        let line_of = |task: Task| {
            strays(overview.strays.iter(), &[task], sample_time())
                .iter()
                .map(|entry| (line(entry), entry.busy))
                .collect::<Vec<_>>()
        };
        let stopping = ("Stopping…".to_owned(), true);
        assert_eq!(line_of(Task::StopStrays(vec![first, second])), [stopping.clone(), stopping.clone()]);
        assert_eq!(line_of(Task::ClosePort { port: port(3001), sure: false })[0], stopping);
        assert!(!line_of(Task::StopStrays(vec![first]))[1].1);
    }

    #[test]
    fn makes_foreign_names_safe() {
        let mut overview = demo_overview();
        overview.projects = vec![ProjectView {
            project: project("Evil\u{202e}\nname", "npm\trun  dev", 3000),
            ..overview.projects[0].clone()
        }];
        let entry = entries(&overview, &[]).remove(0);
        assert_eq!((entry.name.as_str(), entry.rest.as_str()), ("Evil name", " for 2 h, npm run dev"));
    }
}
