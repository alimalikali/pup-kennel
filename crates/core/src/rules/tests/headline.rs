use std::time::Duration;

use super::super::sentences;
use crate::{
    AppGroup, Battery, BatteryState, GroupKind, Headline, Machine, Mood, Origin, ProcessKey, Stray, Topic,
    Usage,
    testing::{port, sample_time},
};

const GB: u64 = 1 << 30;

/// A calm laptop with 16 GB: Chrome holds 4.1 GB, Ledgerly works the hardest, Linux holds the most.
struct Laptop {
    machine: Machine,
    groups: Vec<AppGroup>,
    strays: Vec<Stray>,
}

fn group(kind: GroupKind, name: &str, tenths_of_gb: u64, cpu: f32) -> AppGroup {
    AppGroup { kind, name: name.into(), memory: tenths_of_gb * GB / 10, cpu, processes: 1 }
}

fn stray(name: &str, memory_mb: u64, left_running: bool) -> Stray {
    Stray {
        key: ProcessKey { pid: 1, start_ticks: 1 },
        name: name.into(),
        dir: "/".into(),
        command: "npm run dev".into(),
        ports: vec![port(3000)],
        origin: Origin::Unknown,
        since: sample_time(),
        left_running,
        cpu: 0.0,
        memory: memory_mb << 20,
        processes: Vec::new(),
        saved_as: None,
    }
}

fn laptop() -> Laptop {
    let machine = Machine {
        cores: 8,
        memory: Usage { used: 7 * GB, total: 16 * GB },
        disk: Usage { used: 100 * GB, total: 500 * GB },
        temperature: Some(50.0),
        battery: Some(battery(80, None)),
        ..Machine::default()
    };
    let groups = vec![
        group(GroupKind::App, "Chrome", 41, 120.0),
        group(GroupKind::App, "Ledgerly", 5, 610.0),
        group(GroupKind::System, "Linux and the rest", 60, 20.0),
    ];
    Laptop { machine, groups, strays: Vec::new() }
}

fn battery(percent: u8, minutes: Option<u64>) -> Battery {
    let left = minutes.map(|minutes| Duration::from_secs(minutes * 60));
    Battery { percent, state: BatteryState::Discharging, watts: None, left }
}

/// The most important sentence after a change to the calm laptop.
fn say(change: impl FnOnce(&mut Laptop)) -> (Mood, String) {
    let first = all(change).remove(0);
    (first.mood, first.text)
}

fn all(change: impl FnOnce(&mut Laptop)) -> Vec<Headline> {
    let mut laptop = laptop();
    change(&mut laptop);
    sentences(&laptop.machine, &laptop.groups, &laptop.strays)
}

fn memory(used_percent: u64) -> Usage {
    Usage { used: used_percent * GB / 5, total: 20 * GB }
}

fn disk(free: u64, total: u64) -> Usage {
    Usage { used: total - free, total }
}

const CALM: &str = "All calm. Chrome uses the most memory, 4.1 of your 16 GB.";

#[test]
fn memory_is_full_under_pressure_or_with_less_than_five_percent_left() {
    let full =
        |total: &str| (Mood::Strained, format!("Memory is full: Chrome holds 4.1 of your {total} GB."));
    assert_eq!(say(|laptop| laptop.machine.pressure.memory = 10.0), full("16"));
    assert_eq!(say(|laptop| laptop.machine.pressure.memory = 9.9), (Mood::Calm, CALM.into()));
    assert_eq!(say(|laptop| laptop.machine.memory = memory(96)), full("20"));
    assert_eq!(say(|laptop| laptop.machine.memory = memory(95)).0, Mood::Watch);
}

#[test]
fn memory_gets_full_at_85_percent_and_is_worth_a_word_at_60() {
    let filling = "Memory is getting full: Chrome holds 4.1 of your 20 GB.";
    let watched = "All calm. Memory is the one to watch: Chrome holds 4.1 of your 20 GB.";
    let calm = "All calm. Chrome uses the most memory, 4.1 of your 20 GB.";
    for (percent, mood, text) in [
        (85, Mood::Watch, filling),
        (84, Mood::Calm, watched),
        (60, Mood::Calm, watched),
        (59, Mood::Calm, calm),
    ] {
        assert_eq!(say(|laptop| laptop.machine.memory = memory(percent)), (mood, text.into()), "{percent}");
    }
}

#[test]
fn heat_counts_from_85_degrees_and_strains_from_95() {
    for (degrees, mood, text) in [
        (96.2, Mood::Strained, "Your laptop is very hot, 96 °C. Ledgerly works the hardest."),
        (95.0, Mood::Strained, "Your laptop is very hot, 95 °C. Ledgerly works the hardest."),
        (94.0, Mood::Watch, "Your laptop is hot, 94 °C. Ledgerly works the hardest."),
        (85.0, Mood::Watch, "Your laptop is hot, 85 °C. Ledgerly works the hardest."),
        (84.9, Mood::Calm, CALM),
        (f32::NAN, Mood::Calm, CALM),
    ] {
        assert_eq!(
            say(|laptop| laptop.machine.temperature = Some(degrees)),
            (mood, text.into()),
            "{degrees}"
        );
    }
}

#[test]
fn a_disk_is_full_below_two_percent_or_two_gigabytes_and_nearly_full_below_five_percent() {
    let full = |left: &str| (Mood::Strained, format!("Your disk is full. Only {left} is left."));
    let nearly = |left: &str| (Mood::Watch, format!("Your disk is nearly full. {left} is left."));
    for (free, total, expected) in [
        (19 * GB, 1000 * GB, full("19 GB")),
        (20 * GB, 1000 * GB, nearly("20 GB")),
        (2 * GB - 600 * (1 << 20), 30 * GB, full("1.4 GB")),
        (2 * GB, 30 * GB, (Mood::Calm, CALM.into())),
        (49 * GB, 1000 * GB, nearly("49 GB")),
        (50 * GB, 1000 * GB, (Mood::Calm, CALM.into())),
        (0, 0, (Mood::Calm, CALM.into())),
    ] {
        assert_eq!(say(|laptop| laptop.machine.disk = disk(free, total)), expected, "{free} of {total}");
    }
}

#[test]
fn the_processor_is_busy_from_80_percent() {
    let busy = "Ledgerly keeps the processor busy: 6.1 of your 8 cores.";
    assert_eq!(say(|laptop| laptop.machine.cpu = 80.0), (Mood::Watch, busy.into()));
    assert_eq!(say(|laptop| laptop.machine.cpu = 79.9), (Mood::Calm, CALM.into()));
    let nobody = say(|laptop| {
        laptop.machine.cpu = 81.0;
        laptop.groups[2].cpu = 640.0;
    });
    assert_eq!(nobody, (Mood::Watch, "The processor is busy: 6.5 of your 8 cores are used.".into()));
}

#[test]
fn a_battery_is_low_at_15_percent_while_nothing_charges_it() {
    let watch = |text: &str| (Mood::Watch, text.to_owned());
    let with = |battery| say(|laptop| laptop.machine.battery = battery);
    assert_eq!(with(Some(battery(12, Some(25)))), watch("Battery at 12%, about 25 min left."));
    assert_eq!(with(Some(battery(15, None))), watch("Battery at 15%."));
    assert_eq!(with(Some(battery(16, None))).0, Mood::Calm);
    assert_eq!(with(Some(Battery { state: BatteryState::Charging, ..battery(5, None) })).0, Mood::Calm);
    assert_eq!(with(None).0, Mood::Calm);
}

#[test]
fn dev_servers_left_running_count_from_500_megabytes() {
    let with = |strays: Vec<Stray>| say(|laptop| laptop.strays = strays);
    let one = "debate-lab was left running. It holds 612 MB.";
    let two = "2 dev servers were left running. They hold 760 MB.";
    let used = stray("in-use", 900, false);
    assert_eq!(with(vec![stray("debate-lab", 612, true), used.clone()]), (Mood::Watch, one.into()));
    assert_eq!(with(vec![stray("a", 612, true), stray("b", 148, true)]), (Mood::Watch, two.into()));
    assert_eq!(with(vec![stray("a", 500, true)]).0, Mood::Watch);
    assert_eq!(with(vec![stray("a", 499, true), used]).0, Mood::Calm);
}

#[test]
fn a_saved_dev_server_has_the_same_name_in_the_sentence_as_in_the_list() {
    let (_, text) = say(|laptop| {
        laptop.strays = vec![stray("debate-lab", 612, true)];
        laptop.groups.push(group(GroupKind::Stray(laptop.strays[0].key), "Debate Lab", 6, 0.0));
    });
    assert_eq!(text, "Debate Lab was left running. It holds 612 MB.");
}

#[test]
fn without_a_big_app_the_total_is_named() {
    let without_apps = |used: u64| {
        say(|laptop| {
            laptop.groups.retain(|group| group.kind == GroupKind::System);
            laptop.groups.push(group(GroupKind::App, "Vim", 0, 0.0));
            laptop.machine.memory = Usage { used: used * GB / 10, total: 159 * GB / 10 };
        })
        .1
    };
    assert_eq!(without_apps(152), "Memory is full: 15 of your 16 GB are used.");
    assert_eq!(without_apps(98), "All calm. Memory is the one to watch: 9.8 of your 16 GB are used.");
    assert_eq!(without_apps(21), "All calm. 2.1 of your 16 GB of memory are used.");
    assert_eq!(say(|laptop| laptop.machine = Machine::default()), (Mood::Calm, "All calm.".into()));
}

#[test]
fn everything_that_fits_is_there_in_the_order_of_the_table() {
    let topics =
        |sentences: Vec<Headline>| sentences.iter().map(|sentence| sentence.topic).collect::<Vec<_>>();
    let everything = all(|laptop| {
        laptop.machine.memory = memory(99);
        laptop.machine.disk = disk(GB, 100 * GB);
        laptop.machine.temperature = Some(99.0);
        laptop.machine.cpu = 100.0;
        laptop.machine.battery = Some(battery(3, None));
        laptop.strays = vec![stray("a", 900, true)];
    });
    let order =
        [Topic::Memory, Topic::Heat, Topic::Disk, Topic::Processor, Topic::Battery, Topic::LeftRunning];
    assert_eq!(topics(everything), order);
    let warm = all(|laptop| laptop.machine.temperature = Some(90.0));
    assert_eq!(topics(warm), [Topic::Heat, Topic::Memory], "the calm sentence is always there");
}
