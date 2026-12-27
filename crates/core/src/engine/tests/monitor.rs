use super::*;
use crate::{
    Exit, ExitReason, Machine, Overview, ProjectState, Stray, Topic, Usage,
    engine::{LookError, Monitor},
    store::StoreError,
    testing::port,
    traits::{Clock, Supervisor},
};

impl Laptop {
    fn monitor(&self, projects: &[Project]) -> Monitor {
        Monitor::new(
            Box::new(self.linux.probe()),
            Arc::new(self.linux.clone()),
            self.save(projects),
            UID,
            self.home.path().to_owned(),
        )
        .with_clock(self.clock.clone())
    }

    /// The only dev server outside Kennel, as the window sees it.
    pub fn stray(&self) -> Stray {
        self.monitor(&[]).look().unwrap().strays.remove(0)
    }

    fn pass(&self, milliseconds: u64) {
        self.clock.pause(Duration::from_millis(milliseconds));
    }

    fn asked(&self, what: &str) -> u32 {
        self.linux.state().asked.get(what).copied().unwrap_or(0)
    }

    fn fail(&self, name: &str, code: i32) {
        let exit = Exit { project: id(name), reason: ExitReason::Code(code) };
        self.linux.state().failures.push(exit);
    }

    /// Ledgerly, saved and running, and somebody who looks at it.
    fn with_ledgerly() -> (Self, Project, Monitor) {
        let laptop = Self::new();
        let ledgerly = laptop.project("Ledgerly", "npm run dev", 3000);
        laptop.linux.start(&ledgerly).unwrap();
        let monitor = laptop.monitor(std::slice::from_ref(&ledgerly));
        (laptop, ledgerly, monitor)
    }
}

fn state(overview: &Overview) -> &ProjectState {
    &overview.projects[0].state
}

mod processor_use {
    use super::*;

    #[test]
    fn is_the_time_used_since_the_last_look() {
        let (laptop, _, mut monitor) = Laptop::with_ledgerly();
        let mut share = |milliseconds: u64, used_usec: u64| {
            laptop.pass(milliseconds);
            unit(&laptop.linux, "ledgerly", |unit| unit.cpu_usec += used_usec);
            monitor.look().unwrap().projects[0].cpu
        };
        assert_eq!(share(0, 900_000), 0.0, "nobody knows since when");
        assert_eq!(share(1_000, 500_000), 50.0);
        assert_eq!(share(2_000, 5_000_000), 250.0);
        assert_eq!(share(10, 10_000), 250.0, "too short to say something new");
        assert_eq!(share(990, 90_000), 10.0, "so the next look counts all of it");
    }

    #[test]
    fn begins_at_nothing_after_a_new_start() {
        let (laptop, _, mut monitor) = Laptop::with_ledgerly();
        monitor.look().unwrap();
        laptop.pass(1_000);
        unit(&laptop.linux, "ledgerly", |unit| {
            unit.cgroup_id += 1;
            unit.cpu_usec = 700_000;
        });
        assert_eq!(monitor.look().unwrap().projects[0].cpu, 0.0);
    }
}

mod failures {
    use super::*;

    #[test]
    fn from_before_are_known_from_the_second_look_on() {
        let laptop = Laptop::new();
        laptop.fail("ledgerly", 1);
        let mut monitor = laptop.monitor(&[laptop.project("Ledgerly", "npm run dev", 3000)]);
        assert_eq!(state(&monitor.look().unwrap()), &ProjectState::Off);
        assert_eq!((laptop.asked("failures"), laptop.asked("visitors")), (0, 0), "the first look is fast");
        for _ in 0..3 {
            laptop.pass(1_000);
            let overview = monitor.look().unwrap();
            assert_eq!(state(&overview), &ProjectState::Failed(ExitReason::Code(1)));
        }
        assert_eq!(laptop.asked("failures"), 1);
    }

    #[test]
    fn show_when_a_project_ends_and_go_away_when_it_starts_again() {
        let (laptop, ledgerly, mut monitor) = Laptop::with_ledgerly();
        monitor.look().unwrap();
        monitor.look().unwrap();
        laptop.linux.stop(&ledgerly.id, crate::traits::Stop::Now).unwrap();
        laptop.fail("ledgerly", 137);
        assert_eq!(state(&monitor.look().unwrap()), &ProjectState::Failed(ExitReason::Code(137)));
        assert_eq!(laptop.asked("failures"), 2);

        laptop.linux.start(&ledgerly).unwrap();
        assert_eq!(state(&monitor.look().unwrap()), &ProjectState::Awake);
        laptop.linux.stop(&ledgerly.id, crate::traits::Stop::Now).unwrap();
        assert_eq!(state(&monitor.look().unwrap()), &ProjectState::Off, "somebody stopped it");
    }

    #[test]
    fn may_be_known_to_systemd_a_moment_later() {
        let (laptop, ledgerly, mut monitor) = Laptop::with_ledgerly();
        monitor.look().unwrap();
        monitor.look().unwrap();
        laptop.linux.stop(&ledgerly.id, crate::traits::Stop::Now).unwrap();
        assert_eq!(state(&monitor.look().unwrap()), &ProjectState::Off);
        laptop.fail("ledgerly", 1);
        assert_eq!(state(&monitor.look().unwrap()), &ProjectState::Failed(ExitReason::Code(1)));
        let asked = laptop.asked("failures");
        monitor.look().unwrap();
        assert_eq!(laptop.asked("failures"), asked);
    }

    #[test]
    fn between_two_looks_are_found_when_somebody_knows_of_them() {
        let laptop = Laptop::new();
        let mut monitor = laptop.monitor(&[laptop.project("Ledgerly", "npm run dev", 3000)]);
        monitor.look().unwrap();
        monitor.look().unwrap();
        laptop.fail("ledgerly", 1);
        assert_eq!(state(&monitor.look().unwrap()), &ProjectState::Off, "asking every time is slow");
        monitor.expect_failure();
        assert_eq!(state(&monitor.look().unwrap()), &ProjectState::Failed(ExitReason::Code(1)));
        let asked = laptop.asked("failures");
        monitor.look().unwrap();
        assert_eq!(laptop.asked("failures"), asked);
    }

    #[test]
    fn are_no_reason_to_see_nothing_when_systemd_is_silent() {
        let (laptop, _, mut monitor) = Laptop::with_ledgerly();
        laptop.linux.state().failing.insert("failures".to_owned(), 9);
        for _ in 0..4 {
            assert_eq!(state(&monitor.look().unwrap()), &ProjectState::Awake);
        }
        assert_eq!(laptop.asked("failures"), 1, "asking takes long when nobody answers");
    }
}

mod visitors {
    use super::*;

    /// Takes away the terminal of a dev server.
    fn orphan(laptop: &Laptop) {
        let mut state = laptop.linux.state();
        state.snapshot.processes.retain(|process| process.key.pid != 700);
        state.snapshot.processes.iter_mut().filter(|process| process.key.pid == 701).for_each(|process| {
            process.parent = 900;
        });
    }

    #[test]
    fn are_counted_every_five_seconds_while_there_is_a_dev_server_outside_kennel() {
        let laptop = Laptop::new();
        let mut monitor = laptop.monitor(&[]);
        for _ in 0..10 {
            monitor.look().unwrap();
            laptop.pass(1_000);
        }
        assert_eq!(laptop.asked("visitors"), 0);

        laptop.dev_server(700, "debate-lab", 3001);
        monitor.look().unwrap();
        assert_eq!(laptop.asked("visitors"), 0, "it has a terminal, so nobody needs to know yet");
        for _ in 0..11 {
            laptop.pass(1_000);
            monitor.look().unwrap();
        }
        assert_eq!(laptop.asked("visitors"), 3, "after 1, 6 and 11 seconds");
    }

    #[test]
    fn tell_whether_a_dev_server_was_left_running() {
        let laptop = Laptop::new();
        laptop.dev_server(700, "debate-lab", 3001);
        orphan(&laptop);
        laptop.linux.state().visitors.insert(port(3001), 1);
        let mut monitor = laptop.monitor(&[]);
        monitor.look().unwrap();
        assert!(!monitor.look().unwrap().strays[0].left_running, "somebody is connected");
        laptop.linux.state().visitors.clear();
        laptop.pass(4_900);
        assert!(!monitor.look().unwrap().strays[0].left_running);
        laptop.pass(200);
        assert!(monitor.look().unwrap().strays[0].left_running);

        // Without an answer, the last count stays.
        laptop.linux.state().visitors.insert(port(3001), 1);
        laptop.linux.state().failing.insert("visitors".to_owned(), 1);
        laptop.pass(5_100);
        assert!(monitor.look().unwrap().strays[0].left_running);
        laptop.pass(5_100);
        assert!(!monitor.look().unwrap().strays[0].left_running);
    }

    #[test]
    fn of_a_dev_server_outside_kennel_may_share_its_cgroup() {
        let laptop = Laptop::new();
        laptop.dev_server(700, "debate-lab", 3001);
        orphan(&laptop);
        laptop.linux.state().from_inside.insert(port(3001), 1);
        assert!(!laptop.stray().left_running, "a browser from the same terminal");
    }

    /// Whoever stops everything that was left running looks only once.
    #[test]
    fn are_counted_before_a_dev_server_is_called_left_running() {
        let laptop = Laptop::new();
        laptop.dev_server(700, "debate-lab", 3001);
        orphan(&laptop);
        laptop.linux.state().visitors.insert(port(3001), 1);
        assert!(!laptop.stray().left_running, "somebody is connected");
        laptop.linux.state().visitors.clear();
        assert!(laptop.stray().left_running);

        // Nobody knows who is connected, so somebody may be.
        laptop.linux.state().failing.insert("visitors".to_owned(), 1);
        assert!(!laptop.stray().left_running);

        // The last count was a moment ago and knows nothing of a new port.
        let mut monitor = laptop.monitor(&[]);
        assert!(monitor.look().unwrap().strays[0].left_running);
        laptop.pass(1_000);
        laptop.linux.listen(703, 3002);
        laptop.linux.state().visitors.insert(port(3002), 1);
        assert!(!monitor.look().unwrap().strays[0].left_running, "somebody is connected to the new port");
    }
}

mod logs {
    use super::*;

    #[test]
    fn are_kept_short_once_a_minute_and_not_in_the_first_look() {
        let (laptop, _, mut monitor) = Laptop::with_ledgerly();
        laptop.linux.state().failing.insert("trim ledgerly".into(), 1);
        let mut asked_after = |milliseconds: u64| {
            laptop.pass(milliseconds);
            monitor.look().unwrap();
            laptop.asked("trim ledgerly")
        };
        assert_eq!([0, 59_000, 1_000, 1_000, 58_000, 1_000].map(&mut asked_after), [0, 0, 1, 1, 1, 2]);
    }
}

mod problems {
    use super::*;

    #[test]
    fn with_the_projects_file_last_until_it_is_repaired() {
        let (laptop, ledgerly, mut monitor) = Laptop::with_ledgerly();
        monitor.look().unwrap();
        fs::write(laptop.home.path().join("projects.toml"), "version = 1\n[[project]\n").unwrap();
        for _ in 0..3 {
            assert!(matches!(monitor.look(), Err(LookError::Store(StoreError::Broken { .. }))));
        }
        laptop.save(&[ledgerly.clone(), laptop.project("Portfolio", "npm run dev", 5173)]);
        assert_eq!(monitor.look().unwrap().projects.len(), 2);
    }

    #[test]
    fn with_the_projects_file_need_not_hide_the_laptop() {
        let (laptop, _, mut monitor) = Laptop::with_ledgerly();
        assert!(monitor.look_past_mistakes().unwrap().1.is_none());
        fs::write(laptop.home.path().join("projects.toml"), "version = 1\n[[project]\n").unwrap();
        for _ in 0..2 {
            let (overview, mistake) = monitor.look_past_mistakes().unwrap();
            assert_eq!(overview.projects.len(), 1, "the projects from before");
            assert!(matches!(mistake, Some(StoreError::Broken { .. })));
        }
    }

    #[test]
    fn with_the_kernel_or_systemd_are_told() {
        let (laptop, _, mut monitor) = Laptop::with_ledgerly();
        for (what, times) in [("refresh", 1), ("units", 1)] {
            laptop.linux.state().failing.insert(what.to_owned(), times);
            assert!(monitor.look().is_err(), "{what}");
            assert!(monitor.look().is_ok(), "{what}");
        }
    }
}

mod sentence {
    use super::*;

    const GB: u64 = 1 << 30;

    /// How busy the laptop is: memory used, of 16 GB, and the processor in percent.
    fn busy(memory: f64, cpu: f32) -> Machine {
        Machine {
            cores: 8,
            cpu,
            memory: Usage { used: (memory * GB as f64) as u64, total: 16 * GB },
            disk: Usage { used: 200 * GB, total: 500 * GB },
            ..Machine::default()
        }
    }

    /// The topics that people read while the laptop goes through this.
    fn topics(looks: &[Machine]) -> Vec<Topic> {
        let laptop = Laptop::new();
        let mut monitor = laptop.monitor(&[]);
        let mut read = |machine: &Machine| {
            laptop.pass(1_000);
            laptop.linux.state().snapshot.machine = machine.clone();
            monitor.look().unwrap().headline.topic
        };
        looks.iter().map(&mut read).collect()
    }

    use Topic::{Heat, Memory, Processor};

    #[test]
    fn stays_until_a_more_serious_topic_came_first_twice() {
        let (calm, working) = (busy(6.0, 5.0), busy(6.0, 90.0));
        assert_eq!(
            topics(&[calm.clone(), working.clone(), calm.clone(), working.clone(), working, calm]),
            [Memory, Memory, Memory, Memory, Processor, Memory],
            "a short peak changes nothing, and what is over goes at once"
        );
    }

    #[test]
    fn stays_until_a_topic_as_serious_came_first_three_times() {
        let working = busy(6.0, 90.0);
        let both = busy(14.0, 90.0);
        assert_eq!(
            topics(&[working.clone(), both.clone(), both.clone(), working, both.clone(), both.clone(), both]),
            [Processor, Processor, Processor, Processor, Processor, Processor, Memory]
        );
    }

    #[test]
    fn counts_the_looks_of_each_topic() {
        let hot = |machine| Machine { temperature: Some(86.0), ..machine };
        let (working, full) = (hot(busy(6.0, 90.0)), hot(busy(14.0, 5.0)));
        assert_eq!(
            topics(&[hot(busy(6.0, 5.0)), working.clone(), working, full.clone(), full.clone(), full]),
            [Heat, Heat, Heat, Heat, Heat, Memory]
        );
    }

    #[test]
    fn keeps_its_numbers_current_while_another_topic_waits() {
        let laptop = Laptop::new();
        let mut monitor = laptop.monitor(&[]);
        let mut text = |temperature, cpu, memory| {
            let machine = Machine { temperature: Some(temperature), ..busy(memory, cpu) };
            laptop.linux.state().snapshot.machine = machine;
            monitor.look().unwrap().headline.text
        };
        assert!(text(86.0, 5.0, 6.0).contains("hot, 86 °C"));
        assert!(text(88.0, 90.0, 6.0).contains("hot, 88 °C"), "the processor waits for its turn");
        assert!(
            text(96.0, 90.0, 6.0).contains("very hot, 96 °C"),
            "the same topic may become serious at once"
        );
    }
}

mod folders {
    use std::path::PathBuf;

    use super::*;
    use crate::{engine::folders::KnownFolders, traits::Folders};

    fn rename(folder: &str, name: &str) {
        fs::write(Path::new(folder).join("package.json"), format!(r#"{{ "name": "{name}" }}"#)).unwrap();
    }

    #[test]
    fn are_read_again_after_half_a_minute() {
        let laptop = Laptop::new();
        laptop.dev_server(700, "debate-lab", 3001);
        let mut monitor = laptop.monitor(&[]);
        let mut name = || monitor.look().unwrap().strays.remove(0).name;
        assert_eq!(name(), "debate-lab");
        rename(&laptop.folder("debate-lab"), "debate-club");
        laptop.pass(29_900);
        assert_eq!(name(), "debate-lab");
        laptop.pass(200);
        assert_eq!(name(), "debate-club");
    }

    #[test]
    fn that_come_back_are_seen_at_once() {
        let laptop = Laptop::new();
        let project = laptop.project("Ledgerly", "npm run dev", 3000);
        let mut monitor = laptop.monitor(std::slice::from_ref(&project));
        fs::rename(&project.dir, project.dir.with_extension("away")).unwrap();
        assert_eq!(state(&monitor.look().unwrap()), &ProjectState::FolderMissing);
        fs::rename(project.dir.with_extension("away"), &project.dir).unwrap();
        assert_eq!(state(&monitor.look().unwrap()), &ProjectState::Off);
    }

    #[test]
    fn are_not_all_remembered_when_there_are_too_many() {
        let laptop = Laptop::new();
        let folder = laptop.folder("debate-lab");
        let known = KnownFolders::new(laptop.home.path().to_owned());
        for number in 0..250 {
            known.name_of(&PathBuf::from(format!("/nowhere/{number}")));
        }
        assert_eq!(known.name_of(Path::new(&folder)), "debate-lab");
        rename(&folder, "debate-club");
        assert_eq!(known.name_of(Path::new(&folder)), "debate-club");
    }
}
