//! The one sentence that says what matters now.

use crate::{
    AppGroup, Battery, BatteryState, GroupKind, Headline, Machine, Mood, Stray, Topic, Usage, words,
};

/// Dev servers left running are worth a sentence when they hold this much together.
const MUCH_FOR_LEFTOVERS: u64 = 500 << 20;
const GB: u64 = 1 << 30;

/// Every sentence that fits now, the most important first, with at most one per topic. Never empty.
pub fn sentences(machine: &Machine, groups: &[AppGroup], strays: &[Stray]) -> Vec<Headline> {
    let mut sentences: Vec<Headline> = Vec::new();
    for sentence in all(machine, groups, strays) {
        if sentences.iter().all(|other| other.topic != sentence.topic) {
            sentences.push(sentence);
        }
    }
    sentences
}

/// The sentence that matters most.
pub fn first_sentence(machine: &Machine, groups: &[AppGroup], strays: &[Stray]) -> Headline {
    all(machine, groups, strays).next().unwrap_or_else(|| calm(machine, groups))
}

/// The rules in the order of their importance.
fn all<'a>(
    machine: &'a Machine,
    groups: &'a [AppGroup],
    strays: &'a [Stray],
) -> impl Iterator<Item = Headline> {
    let memory = &machine.memory;
    let disk = &machine.disk;
    let is_short_of_memory = machine.pressure.memory >= 10.0 || is_below(memory.free(), 5, memory);
    let is_disk_full = is_below(disk.free(), 2, disk) || disk.free() < 2 * GB;
    let is_disk_nearly_full = is_below(disk.free(), 5, disk);
    let heat = move |least: f32| machine.temperature.filter(|&degrees| degrees >= least);
    let mut rules: Vec<Option<Headline>> = Vec::with_capacity(10);
    rules.push(
        (memory.total > 0 && is_short_of_memory).then(|| {
            say(Mood::Strained, Topic::Memory, format!("Memory is full: {}.", held(memory, groups)))
        }),
    );
    rules.push(heat(95.0).map(|degrees| hot(Mood::Strained, "very hot", degrees, groups)));
    rules.push((disk.total > 0 && is_disk_full).then(|| {
        let text = format!("Your disk is full. Only {} is left.", words::bytes(disk.free()));
        say(Mood::Strained, Topic::Disk, text)
    }));
    rules.push((memory.total > 0 && !is_below(memory.used, 85, memory)).then(|| {
        say(Mood::Watch, Topic::Memory, format!("Memory is getting full: {}.", held(memory, groups)))
    }));
    rules.push((machine.cpu >= 80.0 && machine.cores > 0).then(|| busy(machine, groups)));
    rules.push(heat(85.0).map(|degrees| hot(Mood::Watch, "hot", degrees, groups)));
    rules.push((disk.total > 0 && is_disk_nearly_full).then(|| {
        let text = format!("Your disk is nearly full. {} is left.", words::bytes(disk.free()));
        say(Mood::Watch, Topic::Disk, text)
    }));
    rules.push(machine.battery.as_ref().and_then(low_battery));
    rules.push(left_running(groups, strays));
    rules.push(Some(calm(machine, groups)));
    rules.into_iter().flatten()
}

fn say(mood: Mood, topic: Topic, text: String) -> Headline {
    Headline { mood, topic, text }
}

/// Whether a part is less than this many percent of the whole. In whole numbers, so that nothing is
/// lost at the limit.
fn is_below(part: u64, percent: u128, whole: &Usage) -> bool {
    u128::from(part) * 100 < u128::from(whole.total) * percent
}

/// `Chrome holds 9.2 of your 16 GB`.
fn held(memory: &Usage, groups: &[AppGroup]) -> String {
    let total = words::installed_gigabytes(memory.total);
    match biggest(groups) {
        Some((app, size)) => format!("{} holds {size} of your {total} GB", app.name),
        None => format!("{} of your {total} GB are used", words::gigabytes(memory.used)),
    }
}

/// The app that holds the most memory, and how many GB. Nothing when that would be 0 GB.
fn biggest(groups: &[AppGroup]) -> Option<(&AppGroup, String)> {
    let apps = groups.iter().filter(|group| group.kind != GroupKind::System);
    let app = apps.max_by_key(|group| group.memory)?;
    Some((app, words::gigabytes(app.memory))).filter(|(_, size)| size != "0")
}

/// The app that uses the processor the most, unless Linux itself does.
fn busiest(groups: &[AppGroup]) -> Option<&AppGroup> {
    let group = groups.iter().max_by(|a, b| a.cpu.total_cmp(&b.cpu))?;
    (group.kind != GroupKind::System && group.cpu >= 10.0).then_some(group)
}

fn busy(machine: &Machine, groups: &[AppGroup]) -> Headline {
    let all = f32::from(machine.cores);
    let cores = if machine.cores == 1 { "core" } else { "cores" };
    let text = if let Some(app) = busiest(groups) {
        let part = short(app.cpu / 100.0, all);
        format!("{} keeps the processor busy: {part} of your {all} {cores}.", app.name)
    } else {
        let part = short(machine.cpu / 100.0 * all, all);
        format!("The processor is busy: {part} of your {all} {cores} are used.")
    };
    say(Mood::Watch, Topic::Processor, text)
}

/// One digit behind the point below 10, and none for whole numbers.
fn short(number: f32, most: f32) -> String {
    let tenths = (number.min(most) * 10.0).round() / 10.0;
    if tenths >= 10.0 || tenths.fract() == 0.0 { format!("{tenths:.0}") } else { format!("{tenths:.1}") }
}

fn hot(mood: Mood, how: &str, degrees: f32, groups: &[AppGroup]) -> Headline {
    let reason = busiest(groups).map(|app| format!(" {} works the hardest.", app.name)).unwrap_or_default();
    say(mood, Topic::Heat, format!("Your laptop is {how}, {degrees:.0} °C.{reason}"))
}

fn low_battery(battery: &Battery) -> Option<Headline> {
    let is_low = battery.percent <= 15 && battery.state == BatteryState::Discharging;
    let left = battery.left.map(|left| format!(", about {} left", words::duration(left))).unwrap_or_default();
    is_low.then(|| say(Mood::Watch, Topic::Battery, format!("Battery at {}%{left}.", battery.percent)))
}

fn left_running(groups: &[AppGroup], strays: &[Stray]) -> Option<Headline> {
    let left: Vec<&Stray> = strays.iter().filter(|stray| stray.left_running).collect();
    let memory: u64 = left.iter().map(|stray| stray.memory).sum();
    let size = words::bytes(memory);
    let text = match left.as_slice() {
        _ if memory < MUCH_FOR_LEFTOVERS => return None,
        [stray] => {
            // A saved one is listed by the name of its project.
            let group = groups.iter().find(|group| group.kind == GroupKind::Stray(stray.key));
            let name = group.map_or(&stray.name, |group| &group.name);
            format!("{name} was left running. It holds {size}.")
        }
        several => format!("{} dev servers were left running. They hold {size}.", several.len()),
    };
    Some(say(Mood::Watch, Topic::LeftRunning, text))
}

fn calm(machine: &Machine, groups: &[AppGroup]) -> Headline {
    let memory = &machine.memory;
    let total = words::installed_gigabytes(memory.total);
    let text = if memory.total == 0 {
        "All calm.".to_owned()
    } else if !is_below(memory.used, 60, memory) {
        format!("All calm. Memory is the one to watch: {}.", held(memory, groups))
    } else if let Some((app, size)) = biggest(groups) {
        format!("All calm. {} uses the most memory, {size} of your {total} GB.", app.name)
    } else {
        format!("All calm. {} of your {total} GB of memory are used.", words::gigabytes(memory.used))
    };
    say(Mood::Calm, Topic::Memory, text)
}
