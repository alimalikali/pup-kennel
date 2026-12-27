use std::{
    fs,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use tempfile::TempDir;

use super::{drowsy, open_firefox, save, unit};
use crate::{
    Project,
    engine::{WatchError, Watcher, WatcherTiming},
    store::ProjectStore,
    testing::{FakeClock, FakeLinux, port, project},
    traits::{Clock, Supervisor, SupervisorError},
};

const MINUTE: u64 = 60_000;

/// A pretend Linux and a clock that runs as fast as the test. All moments are in milliseconds.
struct Night {
    linux: FakeLinux,
    clock: FakeClock,
    stop: Arc<AtomicBool>,
    folder: TempDir,
    store: ProjectStore,
}

impl Night {
    /// These projects are saved, and all of them run.
    fn with(projects: &[Project]) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let store = save(folder.path(), projects);
        let linux = FakeLinux::new();
        for project in projects {
            linux.start(project).unwrap();
        }
        linux.state().calls.clear();
        Self { linux, clock: FakeClock::default(), stop: Arc::default(), folder, store }
    }

    /// Ledgerly sleeps, Portfolio is awake.
    fn with_a_sleeper() -> Self {
        let night = Self::with(&[ledgerly(), portfolio()]);
        unit(&night.linux, "ledgerly", |unit| unit.frozen = true);
        night
    }

    fn at(&self, moment: u64, event: impl FnOnce(&FakeLinux) + Send + 'static) -> &Self {
        let linux = self.linux.clone();
        self.clock.at(Duration::from_millis(moment), move || event(&linux));
        self
    }

    /// Check at this moment whether a project sleeps.
    fn expect(&self, moment: u64, id: &'static str, asleep: bool) -> &Self {
        self.at(moment, move |linux| {
            assert_eq!(is_asleep(linux, id), asleep, "whether {id} sleeps after {moment} ms");
        })
    }

    fn stop_at(&self, moment: u64) -> &Self {
        let stop = Arc::clone(&self.stop);
        self.at(moment, move |_| stop.store(true, Ordering::Relaxed))
    }

    fn watcher(&self) -> Watcher {
        Watcher::new(
            self.store.clone(),
            Arc::new(self.linux.clone()),
            Box::new(self.linux.sensor()),
            Box::new(self.linux.probe()),
            Box::new(self.clock.clone()),
            WatcherTiming::default(),
        )
    }

    fn watch(&self) -> Result<(), WatchError> {
        self.watcher().run(&self.stop)
    }

    fn asked(&self, what: &str) -> u32 {
        self.linux.state().asked.get(what).copied().unwrap_or(0)
    }
}

fn ledgerly() -> Project {
    project("Ledgerly", "npm run dev", 3000)
}

fn portfolio() -> Project {
    project("Portfolio", "npm run dev", 5173)
}

fn is_asleep(linux: &FakeLinux, id: &str) -> bool {
    unit(linux, id, |unit| unit.frozen)
}

fn fail(linux: &FakeLinux, what: &str, times: u32) {
    linux.state().failing.insert(what.to_owned(), times);
}

fn knock(linux: &FakeLinux, id: &str) {
    linux.state().knocking.push(id.parse().unwrap());
}

#[test]
fn wakes_a_project_as_soon_as_somebody_visits_it() {
    let night = Night::with_a_sleeper();
    night.expect(20_000, "ledgerly", true).at(20_010, |linux| knock(linux, "ledgerly"));
    night.expect(20_065, "ledgerly", false).stop_at(25_000);
    night.watch().unwrap();
    assert_eq!(night.linux.calls(), ["wake ledgerly"]);
}

#[test]
fn wakes_a_project_soon_that_just_fell_asleep() {
    let night = Night::with(&[ledgerly(), portfolio()]);
    night.at(5_010, |linux| {
        unit(linux, "ledgerly", |unit| unit.frozen = true);
        knock(linux, "ledgerly");
    });
    night.expect(5_310, "ledgerly", false).stop_at(9_000);
    night.watch().unwrap();
}

#[test]
fn does_not_forget_a_visitor_when_the_project_does_not_wake_up_at_once() {
    let night = Night::with_a_sleeper();
    fail(&night.linux, "wake ledgerly", 2);
    // The kernel tells some visits only once.
    night.at(20_010, |linux| knock(linux, "ledgerly")).at(20_060, |linux| linux.state().knocking.clear());
    night.expect(20_120, "ledgerly", true).expect(20_170, "ledgerly", false).stop_at(25_000);
    night.watch().unwrap();
}

#[test]
fn looks_only_after_those_who_sleep() {
    let night = Night::with_a_sleeper();
    night.at(5_000, |linux| unit(linux, "ledgerly", |unit| unit.frozen = false));
    night.at(5_100, |linux| assert_eq!(linux.state().attended, []));
    night.at(7_000, |linux| knock(linux, "ledgerly")).stop_at(9_000);
    night.watch().unwrap();
    assert_eq!(night.linux.calls(), [""; 0]);
    assert_eq!(night.asked("visited"), 100, "twenty times per second, until it woke up");
}

#[test]
fn looks_anew_at_a_project_that_was_started_again() {
    let night = Night::with_a_sleeper();
    night.at(5_500, |linux| unit(linux, "ledgerly", |unit| unit.cgroup_id += 1)).stop_at(9_000);
    night.watch().unwrap();
    assert_eq!(night.asked("attend"), 2);
}

#[test]
fn looks_anew_at_a_project_that_was_awake_for_a_moment() {
    let night = Night::with_a_sleeper();
    night.at(30_500, |linux| unit(linux, "ledgerly", |unit| unit.cpu_usec += 300)).stop_at(61_000);
    night.watch().unwrap();
    assert_eq!(night.asked("attend"), 2);
    assert_eq!(night.linux.calls(), ["reclaim ledgerly", "trim portfolio", "wake ledgerly"]);
}

#[test]
fn gives_memory_back_once_per_nap() {
    let night = Night::with_a_sleeper();
    fail(&night.linux, "reclaim ledgerly", 1);
    let reclaims =
        |linux: &FakeLinux| linux.calls().iter().filter(|call| *call == "reclaim ledgerly").count();
    night.at(59_900, move |linux| assert_eq!(reclaims(linux), 0));
    night.at(5 * MINUTE, move |linux| {
        assert_eq!(reclaims(linux), 1, "also when it did not work");
        unit(linux, "ledgerly", |unit| unit.frozen = false);
    });
    night.at(5 * MINUTE + 5_000, |linux| unit(linux, "ledgerly", |unit| unit.frozen = true));
    night.stop_at(9 * MINUTE).watch().unwrap();
    assert_eq!(reclaims(&night.linux), 2);
}

#[test]
fn puts_a_project_to_sleep_after_its_minutes_and_wakes_it_again() {
    let night = Night::with(&[drowsy(ledgerly(), 10), portfolio()]);
    night.expect(10 * MINUTE - 10, "ledgerly", false).expect(10 * MINUTE + 10, "ledgerly", true);
    // Looked after from the first moment.
    night.at(10 * MINUTE + 20, |linux| knock(linux, "ledgerly"));
    night.expect(10 * MINUTE + 60, "ledgerly", false);
    night.at(10 * MINUTE + 70, |linux| linux.state().knocking.clear());
    night.expect(20 * MINUTE - 100, "ledgerly", false).expect(20 * MINUTE + 11_000, "ledgerly", true);
    night.expect(20 * MINUTE + 11_000, "portfolio", false).stop_at(21 * MINUTE);
    night.watch().unwrap();
}

#[test]
fn keeps_a_project_awake_while_somebody_is_connected() {
    let night = Night::with(&[drowsy(ledgerly(), 10)]);
    night.linux.state().visitors.insert(port(3000), 1);
    night.at(8 * MINUTE, |linux| linux.state().visitors.clear());
    night.expect(18 * MINUTE - 6_000, "ledgerly", false).expect(18 * MINUTE + 6_000, "ledgerly", true);
    night.stop_at(19 * MINUTE).watch().unwrap();
}

#[test]
fn puts_a_project_to_sleep_that_is_only_connected_to_itself() {
    let night = Night::with(&[drowsy(ledgerly(), 10), drowsy(portfolio(), 10)]);
    night.linux.state().from_inside.extend([(port(3000), 2), (port(5173), 1)]);
    night.linux.state().visitors.insert(port(5173), 1);
    night.expect(10 * MINUTE - 10, "ledgerly", false).expect(10 * MINUTE + 10, "ledgerly", true);
    night.expect(20 * MINUTE, "portfolio", false).stop_at(21 * MINUTE).watch().unwrap();
}

#[test]
fn counts_the_browser_that_a_project_opened_as_a_visitor() {
    let night = Night::with(&[drowsy(ledgerly(), 10)]);
    open_firefox(&night.linux, "ledgerly", 700);
    night.linux.state().from_inside.insert(port(3000), 1);
    night.at(15 * MINUTE, |linux| linux.state().from_inside.clear());
    night.expect(25 * MINUTE - 6_000, "ledgerly", false).expect(25 * MINUTE + 6_000, "ledgerly", true);
    night.stop_at(26 * MINUTE).watch().unwrap();
}

#[test]
fn keeps_a_project_awake_while_it_works() {
    let night = Night::with(&[drowsy(ledgerly(), 10), drowsy(portfolio(), 10)]);
    for second in 0..8 * 60 {
        night.at(second * 1000 + 500, |linux| {
            unit(linux, "ledgerly", |unit| unit.cpu_usec += 20_000);
            unit(linux, "portfolio", |unit| unit.cpu_usec += 19_000);
        });
    }
    night.expect(10 * MINUTE + 6_000, "portfolio", true);
    night.expect(18 * MINUTE - 6_000, "ledgerly", false).expect(18 * MINUTE + 6_000, "ledgerly", true);
    night.stop_at(19 * MINUTE).watch().unwrap();
}

#[test]
fn keeps_a_project_awake_that_works_every_half_minute_after_a_long_rest() {
    let night = Night::with(&[drowsy(ledgerly(), 10)]);
    for burst in 10..=16 {
        night.at(burst * 30_000 - 500, |linux| {
            unit(linux, "ledgerly", |unit| unit.cpu_usec += 1_000_000);
        });
    }
    night.expect(18 * MINUTE - 6_000, "ledgerly", false).expect(18 * MINUTE + 6_000, "ledgerly", true);
    night.stop_at(19 * MINUTE).watch().unwrap();
}

#[test]
fn counts_anew_when_a_project_was_started_again() {
    let night = Night::with(&[drowsy(ledgerly(), 10)]);
    // So fast that no look finds it stopped.
    night.at(8 * MINUTE + 500, |linux| {
        let number = unit(linux, "ledgerly", |unit| {
            unit.cgroup_id += 1000;
            unit.cgroup_id
        });
        linux.state().snapshot.listeners.iter_mut().for_each(|listener| listener.cgroup_id = number);
    });
    night.expect(18 * MINUTE - 6_000, "ledgerly", false).expect(18 * MINUTE + 6_000, "ledgerly", true);
    night.stop_at(19 * MINUTE).watch().unwrap();
}

#[test]
fn puts_a_project_to_sleep_that_only_works_for_a_moment_now_and_then() {
    // What turbo does while nobody uses it. Vite is similar, with a third of that every half minute.
    let night = Night::with(&[drowsy(ledgerly(), 10)]);
    for burst in 1..40 {
        night.at(burst * 15_000 + 500, |linux| unit(linux, "ledgerly", |unit| unit.cpu_usec += 85_000));
    }
    night.expect(10 * MINUTE + 6_000, "ledgerly", true).stop_at(11 * MINUTE).watch().unwrap();
}

#[test]
fn does_not_add_the_work_of_a_start_to_what_a_project_does_later() {
    let night = Night::with(&[drowsy(ledgerly(), 1)]);
    // The start alone is not enough to keep it awake for a minute, and neither is the rest.
    night.at(1_500, |linux| unit(linux, "ledgerly", |unit| unit.cpu_usec += 1_150_000));
    for second in 2..70 {
        night.at(second * 1000 + 500, |linux| unit(linux, "ledgerly", |unit| unit.cpu_usec += 2_000));
    }
    night.expect(MINUTE + 1_000, "ledgerly", false).expect(MINUTE + 7_000, "ledgerly", true);
    night.stop_at(2 * MINUTE).watch().unwrap();
}

#[test]
fn keeps_a_project_awake_while_nobody_could_wake_it_or_visitors_can_not_be_counted() {
    let night = Night::with(&[]);
    night.linux.state().silent = true;
    night.linux.start(&drowsy(ledgerly(), 1)).unwrap();
    night.linux.state().silent = false;
    night.linux.start(&drowsy(portfolio(), 1)).unwrap();
    save(night.folder.path(), &[drowsy(ledgerly(), 1), drowsy(portfolio(), 1)]);
    fail(&night.linux, "visitors", 24);
    night.expect(2 * MINUTE, "portfolio", false).expect(3 * MINUTE + 6_000, "portfolio", true);
    night.expect(9 * MINUTE, "ledgerly", false).stop_at(10 * MINUTE).watch().unwrap();
}

#[test]
fn leaves_the_browser_awake_that_a_project_opened() {
    let night = Night::with(&[drowsy(ledgerly(), 1)]);
    open_firefox(&night.linux, "ledgerly", 700);
    fail(&night.linux, "spare ledgerly [700]", 1);
    night.expect(2 * MINUTE - 6_000, "ledgerly", false).stop_at(3 * MINUTE);
    night.watch().unwrap();
    let calls = night.linux.calls();
    let first = calls.iter().filter(|call| !call.starts_with("trim")).take(3).collect::<Vec<_>>();
    assert_eq!(first, ["spare ledgerly [700]", "spare ledgerly [700]", "sleep ledgerly"]);
}

#[test]
fn waits_the_whole_time_again_when_a_project_could_not_sleep() {
    let night = Night::with(&[drowsy(ledgerly(), 10)]);
    fail(&night.linux, "sleep ledgerly", 1);
    night.expect(20 * MINUTE - 100, "ledgerly", false).expect(20 * MINUTE + 11_000, "ledgerly", true);
    night.stop_at(21 * MINUTE).watch().unwrap();
    assert_eq!(night.asked("sleep ledgerly"), 2);
}

#[test]
fn reads_the_laptop_rarely_and_only_for_automatic_sleep() {
    let night = Night::with(&[drowsy(ledgerly(), 10)]);
    night.stop_at(MINUTE).watch().unwrap();
    assert_eq!(night.asked("refresh"), 12);

    let night = Night::with_a_sleeper();
    night.stop_at(MINUTE).watch().unwrap();
    assert_eq!(night.asked("refresh"), 0);
}

#[test]
fn cuts_the_logs_of_running_projects_once_a_minute() {
    let night = Night::with(&[drowsy(ledgerly(), 100), portfolio()]);
    unit(&night.linux, "portfolio", |unit| unit.frozen = true);
    fail(&night.linux, "trim ledgerly", 1);
    night.stop_at(3 * MINUTE + 500).watch().unwrap();
    assert_eq!(night.asked("trim ledgerly"), 3);
    assert_eq!(night.asked("trim portfolio"), 0);
}

#[test]
fn keeps_the_projects_it_knows_while_their_file_has_a_mistake() {
    let night = Night::with(&[drowsy(ledgerly(), 10)]);
    let path = night.store.path().to_owned();
    night.at(5 * MINUTE, move |_| fs::write(path, "[[project]\n").unwrap());
    night.expect(10 * MINUTE + 6_000, "ledgerly", true).stop_at(11 * MINUTE).watch().unwrap();
}

#[test]
fn ends_when_there_is_nothing_to_look_after() {
    let containers = drowsy(project("Shop", "docker compose up", 8080), 1);
    let night = Night::with(&[portfolio(), containers]);
    night.watch().unwrap();
    assert_eq!(night.clock.now(), Duration::from_secs(10));
    assert_eq!(night.linux.calls(), [""; 0]);
}

#[test]
fn stays_for_a_project_that_falls_asleep_at_the_last_moment() {
    let night = Night::with(&[portfolio()]);
    night.at(9_500, |linux| unit(linux, "portfolio", |unit| unit.frozen = true));
    night.at(30_000, |linux| knock(linux, "portfolio"));
    night.watch().unwrap();
    assert_eq!(night.clock.now(), Duration::from_secs(40), "ten seconds after it woke up");
}

#[test]
fn stays_while_somebody_is_about_to_need_it() {
    let night = Night::with(&[portfolio()]);
    let clock = night.clock.clone();
    let check = Box::new(move || clock.now() >= Duration::from_millis(14_600));
    night.watcher().with_exit_check(check).run(&night.stop).unwrap();
    assert_eq!(night.clock.now(), Duration::from_millis(14_750), "it asks again a quarter of a second later");
}

#[test]
fn is_needed_while_a_project_sleeps_or_may_fall_asleep() {
    let is_needed = |night: &Night| Watcher::is_needed(&night.store, &night.linux);
    assert!(is_needed(&Night::with_a_sleeper()));
    assert!(is_needed(&Night::with(&[drowsy(ledgerly(), 10)])));
    let containers = drowsy(project("Shop", "docker compose up", 8080), 1);
    let night = Night::with(&[portfolio(), containers]);
    assert!(!is_needed(&night));
    fail(&night.linux, "units", 1);
    assert!(is_needed(&night), "nobody can tell");
}

#[test]
fn wakes_everybody_when_it_is_asked_to_stop() {
    let night = Night::with_a_sleeper();
    unit(&night.linux, "portfolio", |unit| unit.frozen = true);
    night.stop_at(5_000).watch().unwrap();
    assert!(!is_asleep(&night.linux, "ledgerly") && !is_asleep(&night.linux, "portfolio"));
}

#[test]
fn asks_again_before_it_gives_up() {
    for what in ["visited", "units", "attend"] {
        let night = Night::with_a_sleeper();
        fail(&night.linux, what, 3);
        night.expect(5_000, "ledgerly", true).stop_at(6_000);
        night.watch().unwrap_or_else(|error| panic!("{what}: {error}"));
    }
}

#[test]
fn wakes_everybody_before_it_gives_up() {
    for what in ["visited", "units", "attend"] {
        let night = Night::with_a_sleeper();
        unit(&night.linux, "portfolio", |unit| unit.frozen = true);
        fail(&night.linux, what, 4);
        // Without this, a watcher that does not give up would run for ever.
        night.stop_at(MINUTE);
        assert!(night.watch().is_err(), "{what}");
        assert!(night.clock.now() < Duration::from_secs(1), "{what}");
        assert!(!is_asleep(&night.linux, "ledgerly") && !is_asleep(&night.linux, "portfolio"), "{what}");
    }
}

#[test]
fn wakes_the_others_when_one_does_not_wake_up() {
    let night = Night::with_a_sleeper();
    unit(&night.linux, "portfolio", |unit| unit.frozen = true);
    fail(&night.linux, "wake ledgerly", 100);
    let problem = night.stop_at(5_000).watch().unwrap_err();
    assert!(matches!(problem, WatchError::Supervisor(SupervisorError::Refused { .. })), "{problem}");
    assert!(!is_asleep(&night.linux, "portfolio"));
    assert_eq!(night.asked("wake portfolio"), 1);
    assert_eq!(night.asked("wake ledgerly"), 4);
}

#[test]
fn wakes_those_it_knows_when_systemd_is_silent_at_the_end() {
    let night = Night::with_a_sleeper();
    night.at(4_900, |linux| fail(linux, "units", 100)).stop_at(4_950).watch().unwrap();
    assert!(!is_asleep(&night.linux, "ledgerly"));
}
