//! The numbers about the laptop, and how they changed.

use std::{collections::VecDeque, fmt::Write as _};

use kennel_core::{
    Battery, BatteryState, Machine,
    words::{bytes, duration, installed_gigabytes, percent, rate},
};

use crate::ui::{Chart, Reading, Tone};

/// How many looks the lines cover. A minute, while somebody watches.
const LOOKS: usize = 60;
/// Fewer looks than this are a speck and not a line.
const FEWEST_LOOKS: usize = 5;
/// The box of a line. The window stretches it.
const WIDTH: f32 = 300.0;
const HEIGHT: f32 = 60.0;
/// Room for the thickness of the line.
const EDGE: f32 = 2.0;
/// Traffic below this, in bytes per second, doesn't fill the height, so that silence looks like silence.
const SOME_TRAFFIC: f32 = 200_000.0;

/// So that steady traffic doesn't look like the most there can be.
const HEADROOM: f32 = 1.3;

/// What the laptop did in the last looks.
#[derive(Debug, Default)]
pub struct History {
    processor: VecDeque<f32>,
    memory: VecDeque<f32>,
    network: VecDeque<f32>,
    disk: VecDeque<f32>,
}

impl History {
    /// Remember a look.
    pub fn note(&mut self, machine: &Machine) {
        let sum = |traffic: kennel_core::Throughput| traffic.incoming.saturating_add(traffic.outgoing) as f32;
        for (line, value) in [
            (&mut self.processor, machine.cpu.clamp(0.0, 100.0)),
            (&mut self.memory, machine.memory.share().clamp(0.0, 1.0) * 100.0),
            (&mut self.network, sum(machine.network)),
            (&mut self.disk, sum(machine.disk_traffic)),
        ] {
            if line.len() == LOOKS {
                line.pop_front();
            }
            line.push_back(value);
        }
    }
}

/// The four lines: processor, memory, network and disk.
pub fn charts(machine: &Machine, history: &History) -> Vec<Chart> {
    let chart = |name: &str, value: String, detail: String, tone: Tone, line: &VecDeque<f32>, top: f32| {
        let (line, area) = path(line, top);
        Chart {
            name: name.into(),
            value: value.into(),
            detail: detail.into(),
            tone,
            line: line.into(),
            area: area.into(),
        }
    };
    let busiest = |line: &VecDeque<f32>| line.iter().copied().fold(SOME_TRAFFIC, f32::max) * HEADROOM;
    let worried = |is_worried: bool| if is_worried { Tone::Warning } else { Tone::Quiet };
    let (memory, disk) = (machine.memory, machine.disk_traffic);
    vec![
        chart(
            "Processor",
            percent(machine.cpu),
            format!("of {} cores", machine.cores),
            worried(machine.cpu >= 80.0),
            &history.processor,
            100.0,
        ),
        chart(
            "Memory",
            bytes(memory.used),
            format!("of {} GB", installed_gigabytes(memory.total)),
            worried(memory.share() >= 0.85),
            &history.memory,
            100.0,
        ),
        chart(
            "Network",
            rate(machine.network.incoming),
            format!("in, {} out", rate(machine.network.outgoing)),
            Tone::Quiet,
            &history.network,
            busiest(&history.network),
        ),
        chart(
            "Disk",
            rate(disk.incoming.saturating_add(disk.outgoing)),
            format!("{} free", bytes(machine.disk.free())),
            worried(machine.disk.total > 0 && machine.disk.share() > 0.95),
            &history.disk,
            busiest(&history.disk),
        ),
    ]
}

/// What has no line. A laptop without a battery or a sensor has fewer numbers.
pub fn readings(machine: &Machine) -> Vec<Reading> {
    let plain = |name: &str, value: String, is_worrying: bool| Reading {
        name: name.into(),
        value: value.into(),
        tone: if is_worrying { Tone::Warning } else { Tone::Quiet },
    };
    let mut readings = Vec::new();
    readings.extend(
        machine.temperature.map(|degrees| plain("Temperature", format!("{degrees:.0} °C"), degrees >= 85.0)),
    );
    readings.extend(machine.battery.map(|battery| {
        let is_low = battery.percent <= 15 && battery.state == BatteryState::Discharging;
        plain("Battery", charge(battery), is_low)
    }));
    if machine.swap.total > 0 {
        readings.push(plain("Swap", format!("{} used", bytes(machine.swap.used)), false));
    }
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

/// A line that ends at the right edge with the newest value, and the area below it. `top` fills the height.
fn path(values: &VecDeque<f32>, top: f32) -> (String, String) {
    if values.len() < FEWEST_LOOKS {
        return (String::new(), String::new());
    }
    let step = WIDTH / (LOOKS - 1) as f32;
    let begin = WIDTH - step * (values.len() - 1) as f32;
    let mut line = String::with_capacity(values.len() * 12);
    for (index, value) in values.iter().enumerate() {
        let across = begin + index as f32 * step;
        let down = HEIGHT - EDGE - (value / top).clamp(0.0, 1.0) * (HEIGHT - 2.0 * EDGE);
        let command = if index == 0 { 'M' } else { 'L' };
        // Writing to a String can't fail.
        let _ = write!(line, "{command}{across:.1} {down:.1}");
    }
    let area = format!("{line}L{WIDTH:.1} {HEIGHT:.1}L{begin:.1} {HEIGHT:.1}Z");
    (line, area)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use kennel_core::testing::demo_overview;

    use super::*;

    #[test]
    fn shows_the_numbers_of_the_sample_laptop() {
        let machine = demo_overview().machine;
        let charts = charts(&machine, &History::default());
        let charts: Vec<_> =
            charts.iter().map(|chart| format!("{} {} {}", chart.name, chart.value, chart.detail)).collect();
        assert_eq!(
            charts,
            [
                "Processor 18% of 8 cores",
                "Memory 11 GB of 16 GB",
                "Network 342 KB/s in, 41 KB/s out",
                "Disk 1.5 MB/s 164 GB free",
            ]
        );
        let readings = readings(&machine);
        let readings: Vec<_> = readings.iter().map(|one| format!("{} {}", one.name, one.value)).collect();
        assert_eq!(readings, ["Temperature 58 °C", "Battery 64%, 2 h 10 min left", "Swap 220 MB used"]);
    }

    #[test]
    fn leaves_out_what_the_laptop_does_not_have() {
        assert_eq!(readings(&Machine { cores: 4, ..Machine::default() }), []);
    }

    #[test]
    fn what_is_worrying_has_another_colour() {
        let machine = Machine { cpu: 92.0, temperature: Some(91.0), ..demo_overview().machine };
        assert_eq!(charts(&machine, &History::default())[0].tone, Tone::Warning);
        assert_eq!(readings(&machine)[0].tone, Tone::Warning);
        assert_eq!(readings(&machine)[1].tone, Tone::Quiet);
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

    fn points(line: &str) -> Vec<(f32, f32)> {
        let point = |text: &str| {
            let (x, y) = text.split_once(' ')?;
            Some((x.parse().unwrap(), y.parse().unwrap()))
        };
        line.split(['M', 'L']).filter_map(point).collect()
    }

    #[test]
    fn draws_the_last_sixty_looks_inside_the_box() {
        let mut history = History::default();
        for look in 0..200_u16 {
            history.note(&Machine { cpu: f32::from(look % 101), ..Machine::default() });
        }
        let points = points(&path(&history.processor, 100.0).0);
        assert_eq!(points.len(), LOOKS);
        assert!(points.iter().all(|(x, y)| (0.0..=WIDTH).contains(x) && (0.0..=HEIGHT).contains(y)));
        assert!((points[LOOKS - 1].0 - WIDTH).abs() < 0.1, "the newest value is at the right edge");
    }

    #[test]
    fn a_line_begins_once_it_says_something_and_keeps_the_newest_value_at_the_right() {
        let line = |looks: usize| path(&vec![10.0; looks].into(), 100.0).0;
        assert_eq!(line(FEWEST_LOOKS - 1), "", "a speck says nothing");
        let points = points(&line(FEWEST_LOOKS));
        assert!((points.last().unwrap().0 - WIDTH).abs() < 0.1, "{points:?}");
    }

    #[test]
    fn little_traffic_looks_little() {
        let mut history = History::default();
        for _ in 0..10 {
            let network = kennel_core::Throughput { incoming: 2000, outgoing: 0 };
            history.note(&Machine { network, ..Machine::default() });
        }
        let charts = charts(&Machine::default(), &history);
        assert!(points(&charts[2].line).iter().all(|(_, y)| *y > HEIGHT - 2.0 * EDGE));
    }
}
