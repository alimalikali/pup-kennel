//! The worker on a pretend Linux, with saved projects in a real file.

use std::{
    fs,
    net::{Ipv4Addr, TcpListener},
    num::NonZeroU16,
    path::Path,
    sync::mpsc::RecvTimeoutError,
    time::{Duration, Instant},
};

use kennel_core::{
    Draft, Exit, ExitReason, Port, ProjectId, ProjectState,
    autostart::{AutostartError, StartupProgram},
    store::{ProjectStore, Settings},
    testing::{FakeClock, FakeLinux, UID, port},
    traits::{Stop, Supervisor, SystemClock},
};
use tempfile::TempDir;

use super::*;
use crate::{
    messages::{Offer, Pace},
    shell::folder_picker::NoDialog,
};

/// Longer than anything here takes, also on a busy machine.
const LONG: Duration = Duration::from_secs(20);

/// Writes down what the desktop was asked for, and answers what the test says.
#[derive(Default)]
struct PretendDesktop {
    asked: Arc<Mutex<Vec<String>>>,
    picks: Option<PathBuf>,
    is_broken: bool,
    /// The dialog stays open until the test lets go of this.
    open: Arc<Mutex<()>>,
}

impl PretendDesktop {
    fn ask(&self, what: String) -> Result<(), LaunchError> {
        let failed = Err(LaunchError::Refused(what.clone()));
        lock(&self.asked).push(what);
        if self.is_broken { failed } else { Ok(()) }
    }
}

impl Desktop for PretendDesktop {
    fn pick_folder(&self, window: &str) -> Result<Option<PathBuf>, NoDialog> {
        self.ask(format!("dialog of {window}")).map_err(|_| NoDialog)?;
        drop(lock(&self.open));
        Ok(self.picks.clone())
    }

    fn open_page(&self, port: Port) -> Result<(), LaunchError> {
        self.ask(format!("page {port}"))
    }

    fn open_folder(&self, path: &Path) -> Result<(), LaunchError> {
        self.ask(format!("folder {}", path.display()))
    }

    fn open_file(&self, path: &Path) -> Result<(), LaunchError> {
        self.ask(format!("file {}", path.display()))
    }

    fn startup(&self) -> Vec<StartupProgram> {
        Vec::new()
    }

    fn switch_startup(&self, id: &str, is_on: bool) -> Result<(), AutostartError> {
        self.ask(format!("startup {id} {is_on}")).map_err(|_| AutostartError::Gone(id.to_owned()))
    }

    fn warn(&self, text: &str, _is_urgent: bool) {
        lock(&self.asked).push(format!("warning {text}"));
    }
}

struct Laptop {
    linux: FakeLinux,
    home: TempDir,
}

/// What the window has: a way to ask, and what it hears.
struct Window {
    requests: Sender<Request>,
    events: Receiver<Event>,
    unfinished: Unfinished,
}

impl Laptop {
    fn new() -> Self {
        Self { linux: FakeLinux::new(), home: TempDir::new().unwrap() }
    }

    fn store(&self) -> ProjectStore {
        ProjectStore::new(self.home.path().join("projects.toml"))
    }

    fn draft(&self, name: &str, port: impl Into<Option<u16>>) -> Draft {
        let dir = self.home.path().join("Dev").join(name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("package.json"), "{}").unwrap();
        Draft {
            name: name.into(),
            dir,
            command: "npm run dev".into(),
            port: port.into().map(|number: u16| number.try_into().unwrap()),
            auto_sleep_minutes: None,
        }
    }

    fn save(&self, name: &str, port: impl Into<Option<u16>>) -> ProjectId {
        self.store().add(self.draft(name, port)).unwrap().id
    }

    /// A dev server in a terminal.
    fn dev_server(&self, pid: u32, name: &str, port: u16) {
        let dir = self.draft(name, None).dir;
        let dir = dir.to_str().unwrap();
        self.linux.process(pid, 900, "bash").cwd(dir).terminal(pid);
        self.linux.process(pid + 1, pid, "node").args(&["node", "server.js"]).exe("/usr/bin/node").cwd(dir);
        self.linux.listen(pid + 1, port);
    }

    fn window(&self) -> Window {
        self.window_with(PretendDesktop::default(), Box::new(SystemClock::default()))
    }

    fn window_with(
        &self,
        desktop: PretendDesktop,
        clock: Box<dyn kennel_core::traits::Clock + Sync>,
    ) -> Window {
        let (linux, home) = (&self.linux, self.home.path().to_owned());
        let kennel = Kennel::new(
            self.store(),
            Arc::new(linux.clone()),
            Arc::new(linux.clone()),
            Box::new(linux.probe()),
            clock,
            UID,
            home.clone(),
        );
        let monitor =
            Monitor::new(Box::new(linux.probe()), Arc::new(linux.clone()), self.store(), UID, home.clone());
        let (sender, events) = mpsc::channel();
        let emit: Emit = Arc::new(move |event| drop(sender.send(event)));
        let (requests, unfinished) = start(Arc::new(kennel), monitor, home, emit, Arc::new(desktop));
        let window = Window { requests, events, unfinished };
        assert!(matches!(window.next(), Event::Looked(_)), "the window waits for the first look");
        assert_eq!(window.next(), Event::Settings(Settings::default()));
        window
    }
}

impl Window {
    fn ask(&self, request: Request) -> &Self {
        self.requests.send(request).unwrap();
        self
    }

    fn next(&self) -> Event {
        self.events.recv_timeout(LONG).unwrap()
    }

    /// The next event that is not a look.
    fn news(&self) -> Event {
        loop {
            let event = self.next();
            if !matches!(event, Event::Looked(_)) {
                return event;
            }
        }
    }

    /// Everything that comes within this time.
    fn during(&self, time: Duration) -> Vec<Event> {
        let end = Instant::now() + time;
        let mut events = Vec::new();
        loop {
            match self.events.recv_timeout(end.saturating_duration_since(Instant::now())) {
                Ok(event) => events.push(event),
                Err(RecvTimeoutError::Timeout) => return events,
                Err(RecvTimeoutError::Disconnected) => panic!("the worker is gone"),
            }
        }
    }

    /// Ask for a task and wait for its end.
    fn does(&self, task: &Task) -> Outcome {
        self.ask(Request::Do(task.clone()));
        assert_eq!(self.news(), Event::Began(task.clone()));
        let Event::Ended(ended, outcome) = self.news() else { panic!("the task has no end") };
        assert_eq!(&ended, task);
        outcome
    }
}

fn pick_folder() -> Request {
    Request::PickFolder("x11:2a".into())
}

fn start_of(id: &ProjectId) -> Task {
    Task::Start { id: id.clone(), take_port: false }
}

fn said(text: &str) -> Outcome {
    Outcome::Done(Some(text.into()))
}

fn looks(events: &[Event]) -> usize {
    events.iter().filter(|event| matches!(event, Event::Looked(_))).count()
}

#[test]
fn a_project_starts_and_the_window_sees_it_before_it_hears_the_end() {
    let laptop = Laptop::new();
    let ledgerly = laptop.save("Ledgerly", 3000);
    let window = laptop.window();
    window.ask(Request::Pace(Pace::Paused)).ask(Request::Do(start_of(&ledgerly)));
    assert_eq!(window.next(), Event::Began(start_of(&ledgerly)));
    let Event::Looked(overview) = window.next() else { panic!("no fresh look") };
    assert!(matches!(overview.projects[0].state, ProjectState::Awake), "{:?}", overview.projects[0]);
    assert_eq!(window.next(), Event::Ended(start_of(&ledgerly), said("Ledgerly listens on port 3000")));
}

#[test]
fn every_task_reaches_the_laptop() {
    let laptop = Laptop::new();
    let ledgerly = laptop.save("Ledgerly", 3000);
    let window = laptop.window();
    let quietly = Outcome::Done(None);
    assert_eq!(window.does(&start_of(&ledgerly)), said("Ledgerly listens on port 3000"));
    assert_eq!(window.does(&Task::Sleep(ledgerly.clone())), quietly);
    assert_eq!(window.does(&Task::Wake(ledgerly.clone())), quietly);
    assert_eq!(window.does(&Task::Restart(ledgerly.clone())), said("Ledgerly listens on port 3000"));
    assert_eq!(window.does(&Task::Stop { id: ledgerly.clone(), how: Stop::Now }), quietly);
    let draft = Draft { auto_sleep_minutes: NonZeroU16::new(15), ..laptop.draft("Ledgerly", 3000) };
    assert_eq!(window.does(&Task::Update(ledgerly.clone(), draft)), quietly);
    assert_eq!(window.does(&Task::Remove(ledgerly)), quietly);
    assert_eq!(window.does(&Task::Add(laptop.draft("Portfolio", 5173))), quietly);

    let calls = laptop.linux.calls();
    let calls: Vec<_> =
        calls.iter().filter(|call| call.ends_with("ledgerly") || call.ends_with("now")).collect();
    let expected = ["start", "sleep", "wake", "stop", "start", "stop", "forget"];
    assert_eq!(calls.iter().map(|call| call.split(' ').next().unwrap()).collect::<Vec<_>>(), expected);
    let saved = laptop.store().load().unwrap().projects;
    assert_eq!(saved.iter().map(|project| project.name.as_str()).collect::<Vec<_>>(), ["Portfolio"]);
}

#[test]
fn says_when_a_project_listens_on_another_port() {
    let laptop = Laptop::new();
    laptop.linux.state().silent = true;
    // Its port is free on this machine or not, so the first one is really held.
    let held = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let taken = held.local_addr().unwrap().port();
    for (name, saved, expected) in
        [("Shop", taken, format!("because {taken} was taken")), ("Blog", 1, "not on 1".into())]
    {
        let project = laptop.save(name, saved);
        let (clock, linux) = (FakeClock::default(), laptop.linux.clone());
        clock.at(Duration::from_millis(50), move || {
            let pid = linux.state().units.last().unwrap().pids[0];
            linux.listen(pid, 3001);
        });
        let window = laptop.window_with(PretendDesktop::default(), Box::new(clock));
        assert_eq!(
            window.does(&start_of(&project)),
            said(&format!("{name} listens on port 3001, {expected}")),
        );
        window.does(&Task::Stop { id: project.clone(), how: Stop::Now });
        window.does(&Task::Remove(project));
    }
}

#[test]
fn says_when_a_project_does_not_listen_in_time() {
    let laptop = Laptop::new();
    laptop.linux.state().silent = true;
    let (shop, job) = (laptop.save("Shop", 3000), laptop.save("Job", None));
    let window = laptop.window_with(PretendDesktop::default(), Box::new(FakeClock::default()));
    assert_eq!(window.does(&start_of(&shop)), said("Shop runs, but does not listen on port 3000 yet"));
    assert_eq!(window.does(&start_of(&job)), Outcome::Done(None));
}

#[test]
fn a_project_that_ends_at_once_brings_its_last_lines() {
    let laptop = Laptop::new();
    let shop = laptop.save("Shop", 3000);
    laptop.linux.state().silent = true;
    laptop.linux.state().logs.insert(shop.clone(), vec!["Missing script: dev".into()]);
    let (clock, linux, id) = (FakeClock::default(), laptop.linux.clone(), shop.clone());
    clock.at(Duration::from_millis(100), move || {
        let mut state = linux.state();
        state.units.clear();
        state.failures.push(Exit { project: id, reason: ExitReason::Code(1) });
    });
    let window = laptop.window_with(PretendDesktop::default(), Box::new(clock));
    // The second look asks for earlier failures in any case.
    window.ask(Request::Pace(Pace::Background)).ask(Request::Pace(Pace::Watching)).next();
    window.ask(Request::Do(start_of(&shop)));
    let mut last_look = None;
    let outcome = loop {
        match window.next() {
            Event::Looked(overview) => last_look = Some(overview),
            Event::Ended(_, outcome) => break outcome,
            _ => {}
        }
    };
    let message = "\"Shop\" stopped right after the start (exit code 1)".into();
    assert_eq!(
        outcome,
        Outcome::Failed { message, last_lines: vec!["Missing script: dev".into()], offer: None }
    );
    let failed = ProjectState::Failed(ExitReason::Code(1));
    assert_eq!(last_look.unwrap().projects[0].state, failed, "no look saw it running");
}

#[test]
fn a_taken_port_offers_to_stop_its_holder() {
    let laptop = Laptop::new();
    let ledgerly = laptop.save("Ledgerly", 3000);
    laptop.dev_server(6000, "debate-lab", 3000);
    let window = laptop.window();
    let instead = Task::Start { id: ledgerly.clone(), take_port: true };
    assert_eq!(
        window.does(&start_of(&ledgerly)),
        Outcome::Failed {
            message: "Port 3000 is taken by debate-lab".into(),
            last_lines: vec![],
            offer: Some(Offer::Instead("Stop debate-lab and start".into(), instead.clone())),
        }
    );
    assert_eq!(window.does(&instead), said("Ledgerly listens on port 3000"));
}

#[test]
fn a_port_of_the_system_offers_the_command() {
    let laptop = Laptop::new();
    let service = "/system.slice/system-postgresql.slice/postgresql@16-main.service";
    laptop.linux.listen_as_service(5432, 114, service);
    let database = laptop.save("Database", 5432);
    let window = laptop.window();
    for task in [start_of(&database), Task::ClosePort { port: port(5432), sure: false }] {
        let Outcome::Failed { message, offer, .. } = window.does(&task) else { panic!("it worked") };
        assert!(message.starts_with("Port 5432 is "), "{message}");
        let Some(Offer::Copy(command)) = offer else { panic!("{offer:?}") };
        assert!(command.starts_with("sudo systemctl stop postgresql"), "{command}");
    }
}

#[test]
fn another_program_is_stopped_only_after_a_yes() {
    let laptop = Laptop::new();
    laptop.linux.process(7000, 900, "Discord").args(&["/usr/share/discord/Discord"]);
    laptop.linux.listen(7000, 6463).listen(7000, 6464);
    let window = laptop.window();
    let close = |sure| Task::ClosePort { port: port(6463), sure };
    assert_eq!(
        window.does(&close(false)),
        Outcome::Failed {
            message: "Port 6463 is used by Discord, which is not a dev server".into(),
            last_lines: vec![],
            offer: Some(Offer::Instead("Stop Discord".into(), close(true))),
        }
    );
    assert_eq!(window.does(&close(true)), said("Ports 6463 and 6464 are free"));
    assert_eq!(
        window.does(&close(true)),
        Outcome::Failed { message: "Nothing is using port 6463".into(), last_lines: vec![], offer: None }
    );
}

#[test]
fn dev_servers_outside_kennel_are_stopped_together() {
    let laptop = Laptop::new();
    laptop.dev_server(6000, "one", 3001);
    laptop.dev_server(6100, "two", 3002);
    laptop.dev_server(6200, "three", 3003);
    laptop.linux.state().immortal.push(6201);
    let window = laptop.window();
    window.ask(Request::Pace(Pace::Background)).ask(Request::Pace(Pace::Watching));
    let Event::Looked(overview) = window.next() else { panic!("no look") };
    let keys = |ports: &[u16]| {
        let is_wanted = |stray: &&Stray| stray.ports.iter().any(|port| ports.contains(&port.get()));
        overview.strays.iter().filter(is_wanted).map(|stray| stray.key).collect::<Vec<_>>()
    };
    assert_eq!(window.does(&Task::StopStrays(keys(&[3001, 3002]))), Outcome::Done(None));
    let Outcome::Failed { message, .. } = window.does(&Task::StopStrays(keys(&[3003]))) else {
        panic!("it ended")
    };
    assert!(message.contains("6201"), "{message}");
    let left: Vec<u16> = laptop.linux.state().snapshot.listeners.iter().map(|one| one.port.get()).collect();
    assert_eq!(left, [3003]);
}

#[test]
fn a_slow_task_holds_up_neither_looks_nor_others() {
    let laptop = Laptop::new();
    laptop.linux.state().silent = true;
    let (slow, other) = (laptop.save("Slow", 3000), laptop.save("Other", None));
    let window = laptop.window();
    let slow = start_of(&slow);
    window.ask(Request::Do(slow.clone()));
    assert_eq!(window.news(), Event::Began(slow));
    window.ask(Request::Do(Task::Add(laptop.draft("New", 4000))));
    let events = window.during(Duration::from_millis(1500));
    assert!(looks(&events) >= 2, "{} looks", looks(&events));
    assert!(events.iter().any(|event| matches!(event, Event::Ended(Task::Add(_), Outcome::Done(None)))));
    assert!(matches!(window.does(&Task::Remove(other)), Outcome::Done(None)));
}

#[test]
fn tasks_for_one_project_wait_for_each_other() {
    let laptop = Laptop::new();
    let web = laptop.save("Web", 3000);
    laptop.linux.state().stubborn.push(web.clone());
    let window = laptop.window();
    window.does(&start_of(&web));
    window.ask(Request::Pace(Pace::Paused));
    let (start, stop) = (start_of(&web), Task::Stop { id: web.clone(), how: Stop::Gently });
    for task in [&stop, &start, &stop, &start] {
        window.ask(Request::Do(task.clone()));
    }
    assert_eq!(window.news(), Event::Began(stop.clone()));
    assert_eq!(window.during(Duration::from_millis(100)), [], "the start waits for the stop");
    laptop.linux.stop(&web, Stop::Now).unwrap();
    let news: Vec<_> = (0..3).map(|_| window.news()).collect();
    assert!(news.contains(&Event::Ended(stop, Outcome::Done(None))));
    assert!(news.contains(&Event::Began(start)));
    assert_eq!(window.during(Duration::from_millis(100)), [], "each was asked for twice and done once");
    laptop.linux.state().calls.retain(|call| call != "failures");
    assert_eq!(laptop.linux.calls(), ["start web", "stop web", "stop web now", "start web"]);
}

#[test]
fn a_project_that_does_not_come_up_can_be_stopped() {
    let laptop = Laptop::new();
    laptop.linux.state().silent = true;
    let slow = laptop.save("Slow", 3000);
    let window = laptop.window();
    window.ask(Request::Do(start_of(&slow)));
    while !matches!(window.next(), Event::Looked(view) if view.projects[0].state == ProjectState::Starting) {}
    window.ask(Request::Pace(Pace::Paused));
    let asked = Instant::now();
    assert_eq!(window.does(&Task::Stop { id: slow, how: Stop::Gently }), Outcome::Done(None));
    assert!(asked.elapsed() < Duration::from_secs(5), "it waited for the start");
}

#[test]
fn force_does_not_wait_for_a_gentle_stop() {
    let laptop = Laptop::new();
    let web = laptop.save("Web", 3000);
    laptop.linux.state().stubborn.push(web.clone());
    let window = laptop.window();
    window.does(&start_of(&web));
    window.ask(Request::Pace(Pace::Paused));
    let stop = |how| Task::Stop { id: web.clone(), how };
    window.ask(Request::Do(stop(Stop::Gently)));
    assert_eq!(window.news(), Event::Began(stop(Stop::Gently)));
    window.ask(Request::Do(stop(Stop::Now)));
    assert_eq!(window.news(), Event::Began(stop(Stop::Now)));
    for _ in 0..2 {
        assert!(matches!(window.news(), Event::Ended(_, Outcome::Done(None))));
    }
}

#[test]
fn a_project_that_has_ended_already_counts_as_stopped() {
    let laptop = Laptop::new();
    let web = laptop.save("Web", 3000);
    for how in [Stop::Gently, Stop::Now] {
        assert_eq!(laptop.window().does(&Task::Stop { id: web.clone(), how }), Outcome::Done(None));
    }
}

#[test]
fn the_pace_decides_when_it_looks() {
    let laptop = Laptop::new();
    let window = laptop.window();
    let count = |time| looks(&window.during(time));
    let looked = count(Duration::from_millis(2500));
    assert!((1..=2).contains(&looked), "{looked} looks instead of one a second");
    window.ask(Request::Pace(Pace::Paused));
    assert_eq!(count(Duration::from_millis(1500)), 0);
    window.ask(Request::Pace(Pace::Background));
    assert_eq!(count(Duration::from_millis(1500)), 1, "at once, and then not for a while");
    window.ask(Request::Pace(Pace::Watching));
    assert_eq!(count(Duration::from_millis(500)), 1, "at once");
    window.ask(Request::Pace(Pace::Background));
    assert_eq!(count(Duration::from_millis(1500)), 0, "a slower pace is no reason to look");
}

#[test]
fn a_problem_is_told_once() {
    let laptop = Laptop::new();
    let window = laptop.window();
    laptop.linux.state().failing.insert("refresh".into(), 2);
    assert!(matches!(window.next(), Event::LookFailed(_)));
    assert!(matches!(window.next(), Event::Looked(_)), "the second failure is no news");

    window.ask(Request::Pace(Pace::Paused));
    window.during(Duration::from_millis(100));
    laptop.linux.state().failing.insert("units".into(), 1);
    let task = Task::StopStrays(vec![]);
    window.ask(Request::Do(task.clone()));
    assert_eq!(window.next(), Event::Began(task.clone()));
    assert!(matches!(window.next(), Event::LookFailed(_)));
    assert_eq!(window.next(), Event::Ended(task, Outcome::Done(None)));
}

#[test]
fn a_mistake_in_the_projects_file_hides_nothing() {
    let laptop = Laptop::new();
    let window = laptop.window();
    fs::write(laptop.store().path(), "version = 1\n[[project]\n").unwrap();
    let Event::Mistake(Some(mistake)) = window.news() else { panic!("nobody hears of it") };
    assert!(mistake.starts_with("~/projects.toml has a mistake in it"), "{mistake}");
    let events = window.during(Duration::from_millis(1500));
    assert!(
        looks(&events) == events.len() && !events.is_empty(),
        "told once, and it still looks: {events:?}"
    );

    fs::write(laptop.store().path(), "version = 1\n").unwrap();
    assert_eq!(window.news(), Event::Mistake(None));
}

#[test]
fn the_output_of_a_project_is_followed() {
    let laptop = Laptop::new();
    let shop = laptop.save("Shop", 3000);
    let logs = laptop.home.path().join("logs");
    fs::create_dir(&logs).unwrap();
    laptop.linux.state().logs_in.clone_from(&logs);
    let print = |lines: &[&str]| {
        let lines: Vec<String> = lines.iter().map(|&line| line.into()).collect();
        fs::write(logs.join("shop.log"), lines.join("\n")).unwrap();
        laptop.linux.state().logs.insert(shop.clone(), lines);
    };
    let log = |lines: &[&str]| Event::Log(shop.clone(), lines.iter().map(|&line| line.into()).collect());

    let window = laptop.window();
    window.ask(Request::Pace(Pace::Background)).ask(Request::FollowLog(Some(shop.clone())));
    assert_eq!(window.news(), log(&[]), "at once, also without a file");
    print(&["one"]);
    assert_eq!(window.news(), log(&["one"]));
    let many: Vec<String> = (1..=20).map(|number| number.to_string()).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    print(&many);
    assert_eq!(window.news(), log(&many[8..]), "the last twelve");
    let is_log = |event: &Event| matches!(event, Event::Log(..));
    assert!(!window.during(Duration::from_millis(700)).iter().any(is_log), "nothing new, nothing told");

    window.ask(Request::Pace(Pace::Paused));
    window.during(Duration::from_millis(100));
    print(&["hidden"]);
    assert_eq!(window.during(Duration::from_millis(700)), []);
    window.ask(Request::Pace(Pace::Watching));
    assert_eq!(window.news(), log(&["hidden"]));

    window.ask(Request::FollowLog(None));
    window.during(Duration::from_millis(100));
    print(&["unread"]);
    assert!(!window.during(Duration::from_millis(700)).iter().any(is_log));
}

#[test]
fn the_desktop_is_asked_and_its_problems_are_told() {
    let laptop = Laptop::new();
    let shop = laptop.save("Shop", 3000);
    let picked = laptop.home.path().join("Dev/new one");
    let desktop = PretendDesktop { picks: Some(picked.clone()), ..Default::default() };
    let asked = Arc::clone(&desktop.asked);
    let window = laptop.window_with(desktop, Box::new(SystemClock::default()));
    let folder = laptop.home.path().join("Dev");
    let requests = [
        (Request::OpenPage(port(3000)), "page 3000".to_owned()),
        (Request::OpenFolder(folder.clone()), format!("folder {}", folder.display())),
        (Request::OpenLog(shop.clone()), "file /home/ali/.local/state/pup-kennel/logs/shop.log".into()),
    ];
    for (request, expected) in requests {
        window.ask(request);
        let start = Instant::now();
        while lock(&asked).last() != Some(&expected) {
            assert!(start.elapsed() < LONG, "{:?} instead of {expected}", lock(&asked));
            thread::sleep(Duration::from_millis(5));
        }
    }
    window.ask(pick_folder());
    assert_eq!(window.news(), Event::Picked(Some(picked)));

    let window = laptop.window_with(
        PretendDesktop { is_broken: true, ..Default::default() },
        Box::new(SystemClock::default()),
    );
    window.ask(pick_folder());
    assert_eq!(window.news(), Event::NoFolderDialog);
    window.ask(Request::OpenFolder(folder));
    let Event::Problem(problem) = window.news() else { panic!("the problem was not told") };
    assert!(problem.starts_with("Could not open folder ~/Dev."), "{problem}");
}

#[test]
fn a_second_click_opens_no_second_dialog() {
    let laptop = Laptop::new();
    let desktop = PretendDesktop::default();
    let (asked, dialog) = (Arc::clone(&desktop.asked), Arc::clone(&desktop.open));
    let open = lock(&dialog);
    let window = laptop.window_with(desktop, Box::new(SystemClock::default()));
    window.ask(pick_folder()).ask(pick_folder());
    window.during(Duration::from_millis(200));
    drop(open);
    assert_eq!(window.news(), Event::Picked(None));
    assert_eq!(*lock(&asked), ["dialog of x11:2a"]);
}

#[test]
fn a_folder_says_what_it_is() {
    let laptop = Laptop::new();
    let window = laptop.window();
    for dir in [laptop.draft("shop", None).dir, "/no/such/folder".into()] {
        window.ask(Request::Suggest(dir.clone()));
        let Event::Suggested(about, _) = window.news() else { panic!("no suggestion") };
        assert_eq!(about, dir);
    }
}

#[test]
fn settings_are_saved_and_told() {
    let laptop = Laptop::new();
    let window = laptop.window();
    let on = Settings { tray_icon: true, ..Settings::default() };
    window.ask(Request::SetSettings(on.clone()));
    assert_eq!(window.news(), Event::Settings(on.clone()));
    assert_eq!(laptop.store().load().unwrap().settings, on);

    // Somebody changes the file in an editor.
    fs::write(laptop.store().path(), "version = 1\n").unwrap();
    assert_eq!(window.news(), Event::Settings(Settings::default()));

    // A file with a mistake is never overwritten, and the switch goes back.
    fs::write(laptop.store().path(), "a mistake").unwrap();
    window.ask(Request::Pace(Pace::Paused));
    window.during(Duration::from_millis(100));
    window.ask(Request::SetSettings(on));
    assert!(matches!(window.news(), Event::Problem(_)));
    assert_eq!(window.news(), Event::Settings(Settings::default()));
    assert_eq!(fs::read_to_string(laptop.store().path()).unwrap(), "a mistake");
}

#[test]
fn it_ends_when_the_window_closes_and_waits_for_nothing() {
    let laptop = Laptop::new();
    laptop.linux.state().silent = true;
    let slow = laptop.save("Slow", 3000);
    let Window { requests, events, unfinished } = laptop.window();
    requests.send(Request::Do(start_of(&slow))).unwrap();
    while events.recv_timeout(LONG).unwrap() != Event::Began(start_of(&slow)) {}
    drop(requests);
    let start = Instant::now();
    unfinished.wait();
    assert!(start.elapsed() < Duration::from_secs(5), "the project comes up without Kennel");
    // The task holds on to its way to speak, but nobody looks any more.
    while events.recv_timeout(Duration::from_millis(1500)).is_ok() {
        assert!(start.elapsed() < LONG, "it still looks");
    }
    assert!(laptop.linux.calls().contains(&"start slow".into()));
}

#[test]
fn what_was_asked_for_is_done_also_when_the_window_closes() {
    let laptop = Laptop::new();
    let web = laptop.save("Web", 3000);
    laptop.linux.state().stubborn.push(web.clone());
    let window = laptop.window();
    window.does(&start_of(&web));
    window.ask(Request::Do(Task::Restart(web.clone())));
    drop(window.requests);
    let linux = laptop.linux.clone();
    let stopped = web.clone();
    let person = thread::spawn(move || {
        thread::sleep(Duration::from_millis(300));
        linux.stop(&stopped, Stop::Now).unwrap();
    });
    window.unfinished.wait();
    assert!(person.is_finished(), "it did not wait for the restart");
    assert_eq!(laptop.linux.calls().last().unwrap(), "start web");
}

#[test]
fn an_app_that_stays_open_is_forced_only_when_somebody_says_so() {
    let laptop = Laptop::new();
    laptop.linux.process(600, 900, "chrome").exe("/opt/google/chrome/chrome").uses(300, 0, 0.0);
    laptop.linux.state().immortal.push(600);
    let window = laptop.window();
    let quit = |how| Task::QuitApp { name: "Chrome".into(), how };
    let Outcome::Failed { offer, .. } = window.does(&quit(Stop::Gently)) else { panic!("it can't quit") };
    assert_eq!(offer, Some(Offer::Instead("Force quit".into(), quit(Stop::Now))));
    laptop.linux.state().immortal.clear();
    assert_eq!(window.does(&quit(Stop::Now)), said("Chrome has quit"));
}

#[test]
fn a_startup_switch_reaches_the_desktop_and_the_list_comes_back() {
    let asked = Arc::default();
    let desktop = PretendDesktop { asked: Arc::clone(&asked), ..PretendDesktop::default() };
    let window = Laptop::new().window_with(desktop, Box::new(SystemClock::default()));
    let task = Task::SwitchStartup { id: "a.desktop".into(), is_on: false };
    window.ask(Request::Do(task.clone()));
    assert_eq!(window.news(), Event::Began(task.clone()));
    assert_eq!(window.news(), Event::Startup(Vec::new()));
    assert_eq!(window.news(), Event::Ended(task, Outcome::Done(None)));
    assert_eq!(*lock(&asked), ["startup a.desktop false"]);
}

#[test]
fn trouble_is_shown_on_the_desktop_only_while_nobody_looks() {
    let laptop = Laptop::new();
    laptop.linux.state().snapshot.machine.temperature = Some(97.0);
    let asked = Arc::default();
    let desktop = PretendDesktop { asked: Arc::clone(&asked), ..PretendDesktop::default() };
    let window = laptop.window_with(desktop, Box::new(SystemClock::default()));
    window.ask(Request::Pace(Pace::Background));
    let start = Instant::now();
    while lock(&asked).is_empty() {
        assert!(start.elapsed() < LONG, "no warning came");
        thread::sleep(Duration::from_millis(20));
    }
    assert!(lock(&asked)[0].starts_with("warning Your laptop is very hot"), "{asked:?}");
    assert_eq!(lock(&asked).len(), 1);
}
