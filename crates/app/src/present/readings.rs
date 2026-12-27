//! The numbers under the sentence.

use std::collections::VecDeque;

use kennel_core::{
    Battery, BatteryState, Machine,
    words::{bytes, duration, percent, rate},
};

use crate::ui::Reading;

/// How many looks the small lines cover. A minute, while somebody watches.
const LOOKS: usize = 60;
/// Fewer looks than this are a speck and not a line.
const FEWEST_LOOKS: usize = 5;
/// The box of a small line.
const WIDTH: f32 = 64.0;
const HEIGHT: f32 = 18.0;
/// Room for the thickness of the line.
const EDGE: f32 = 2.0;

/// What the processor and the memory did in the last looks, in percent.
#[derive(Debug, Default)]
pub struct History {
    processor: VecDeque<f32>,
    memory: VecDeque<f32>,
}

impl History {
    /// Remember a look.
    pub fn note(&mut self, machine: &Machine) {
        for (line, value) in
            [(&mut self.processor, machine.cpu), (&mut self.memory, machine.memory.share() * 100.0)]
        {
            if line.len() == LOOKS {
                line.pop_front();
            }
            line.push_back(value.clamp(0.0, 100.0));
        }
    }
}

/// What the laptop has, in a fixed order. A laptop without a battery or a sensor has fewer numbers.
pub fn readings(machine: &Machine, history: &History) -> Vec<Reading> {
    let plain =
        |name: &str, value: String| Reading { name: name.into(), value: value.into(), line: "".into() };
    let mut readings = vec![
        Reading { line: path(&history.processor, 20.0).into(), ..plain("Processor", percent(machine.cpu)) },
        Reading {
            line: path(&history.memory, 10.0).into(),
            ..plain("Memory", format!("{} used", bytes(machine.memory.used)))
        },
    ];
    readings.extend(machine.temperature.map(|degrees| plain("Temperature", format!("{degrees:.0} °C"))));
    readings.extend(machine.battery.map(|battery| plain("Battery", charge(battery))));
    if machine.disk.total > 0 {
        readings.push(plain("Disk", format!("{} free", bytes(machine.disk.free()))));
    }
    let network = machine.network;
    readings.push(plain("Network", format!("{} in, {} out", rate(network.incoming), rate(network.outgoing))));
    readings
}

fn charge(battery: Battery) -> String {
    let percent = battery.percent;
    match (battery.state, battery.left) {
        (BatteryState::Discharging, Some(left)) => format!("{percent}%, {} left", duration(left)),
        (BatteryState::Discharging, None) => format!("{percent}%"),
        (BatteryState::Charging, _) => format!("{percent}%, charging"),
        (BatteryState::Idle, _) => format!("{percent}%, plugged in"),
    }
}

/// A small line that grows from the left and moves on once it is full. Changes smaller than `calm` percent
/// points don't fill the height, so that noise looks like noise.
fn path(values: &VecDeque<f32>, calm: f32) -> String {
    use std::fmt::Write as _;

    if values.len() < FEWEST_LOOKS {
        return String::new();
    }
    let lowest = values.iter().copied().fold(f32::MAX, f32::min);
    let highest = values.iter().copied().fold(f32::MIN, f32::max);
    let span = (highest - lowest).max(calm);
    let bottom = f32::midpoint(lowest, highest) - span / 2.0;
    let step = (WIDTH - 2.0 * EDGE) / (LOOKS - 1) as f32;

    let mut path = String::with_capacity(values.len() * 11);
    for (index, value) in values.iter().enumerate() {
        let across = EDGE + index as f32 * step;
        let down = HEIGHT - EDGE - (value - bottom) / span * (HEIGHT - 2.0 * EDGE);
        let command = if index == 0 { 'M' } else { 'L' };
        // Writing to a String can't fail.
        let _ = write!(path, "{command}{across:.1} {down:.1}");
    }
    path
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use kennel_core::testing::demo_overview;

    use super::*;

    fn texts(machine: &Machine) -> Vec<String> {
        readings(machine, &History::default())
            .iter()
            .map(|reading| format!("{} {}", reading.name, reading.value))
            .collect()
    }

    #[test]
    fn shows_the_numbers_of_the_drawing() {
        assert_eq!(
            texts(&demo_overview().machine),
            [
                "Processor 18%",
                "Memory 11 GB used",
                "Temperature 58 °C",
                "Battery 64%, 2 h 10 min left",
                "Disk 164 GB free",
                "Network 342 KB/s in, 41 KB/s out",
            ]
        );
    }

    #[test]
    fn leaves_out_what_the_laptop_does_not_have() {
        let machine = Machine { cores: 4, ..Machine::default() };
        assert_eq!(texts(&machine), ["Processor 0%", "Memory 0 MB used", "Network 0 KB/s in, 0 KB/s out"]);
    }

    #[test]
    fn says_what_the_battery_does() {
        let battery = |state, left| charge(Battery { percent: 64, state, watts: None, left });
        let hour = Some(Duration::from_secs(3600));
        assert_eq!(battery(BatteryState::Discharging, hour), "64%, 1 h left");
        assert_eq!(battery(BatteryState::Discharging, None), "64%");
        assert_eq!(battery(BatteryState::Charging, hour), "64%, charging");
        assert_eq!(battery(BatteryState::Idle, None), "64%, plugged in");
    }

    #[test]
    fn draws_the_last_sixty_looks_inside_the_box() {
        let mut history = History::default();
        assert_eq!(path(&history.processor, 20.0), "");
        for look in 0..200_u16 {
            history.note(&Machine { cpu: f32::from(look % 101), ..Machine::default() });
        }
        let line = path(&history.processor, 20.0);
        let numbers: Vec<f32> =
            line.split(['M', 'L', ' ']).filter(|text| !text.is_empty()).map(|n| n.parse().unwrap()).collect();
        assert_eq!(numbers.len(), 2 * LOOKS);
        assert!(numbers.iter().step_by(2).all(|x| (0.0..=WIDTH).contains(x)));
        assert!(numbers.iter().skip(1).step_by(2).all(|y| (0.0..=HEIGHT).contains(y)));
        assert!((numbers[118] - (WIDTH - EDGE)).abs() < 0.01, "the newest value is at the right edge");
    }

    #[test]
    fn keeps_small_changes_small() {
        let height = |values: &[f32]| {
            let line = path(&values.iter().copied().collect(), 20.0);
            let ys: Vec<f32> = line
                .split(['M', 'L'])
                .filter_map(|point| point.split_once(' '))
                .map(|(_, y)| y.parse().unwrap())
                .collect();
            ys.iter().copied().fold(f32::MIN, f32::max) - ys.iter().copied().fold(f32::MAX, f32::min)
        };
        assert!(height(&[10.0, 12.0, 10.0, 12.0, 10.0]) < 2.0);
        assert!((height(&[10.0, 90.0, 10.0, 90.0, 10.0]) - 14.0).abs() < 0.1);
    }

    #[test]
    fn a_new_line_grows_from_the_left() {
        let line = |looks: usize| path(&vec![10.0; looks].into(), 20.0);
        assert_eq!(line(FEWEST_LOOKS - 1), "", "a speck says nothing");
        assert!(line(FEWEST_LOOKS).starts_with("M2.0 "), "{}", line(FEWEST_LOOKS));
    }
}
