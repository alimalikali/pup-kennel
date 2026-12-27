//! Temperature and battery. Asking for them can take tens of milliseconds, because a small chip on the
//! mainboard has to answer, so a helper thread does it and a refresh never waits for it.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{Receiver, RecvTimeoutError, channel},
    },
    thread,
    time::{Duration, Instant},
};

use kennel_core::{Battery, BatteryState};

const TEMPERATURE_LASTS: Duration = Duration::from_secs(5);
const BATTERY_LASTS: Duration = Duration::from_secs(15);

/// Below this many watts, the time that is left would be a guess.
const ENOUGH_POWER: f32 = 0.5;

/// The last values, and the helper that reads new ones.
pub struct Sensors {
    sys: Arc<Path>,
    helper: Option<Receiver<Reading>>,
    pub temperature: Option<f32>,
    pub battery: Option<Battery>,
    temperature_at: Option<Instant>,
    battery_at: Option<Instant>,
}

/// What a helper found.
enum Reading {
    Temperature(Option<f32>),
    Battery(Option<Battery>),
}

impl Sensors {
    pub fn new(sys: &Path) -> Self {
        Self {
            sys: sys.into(),
            helper: None,
            temperature: None,
            battery: None,
            temperature_at: None,
            battery_at: None,
        }
    }

    /// Send a helper if a value is old. There is never more than one, however slow it is.
    pub fn ask(&mut self) {
        let is_old = |at: Option<Instant>, lasts| at.is_none_or(|at| at.elapsed() >= lasts);
        let temperature = is_old(self.temperature_at, TEMPERATURE_LASTS);
        let battery = is_old(self.battery_at, BATTERY_LASTS);
        if self.helper.is_some() || !(temperature || battery) {
            return;
        }
        let (sender, receiver) = channel();
        let sys = self.sys.clone();
        let work = move || {
            if temperature {
                let _ = sender.send(Reading::Temperature(read_temperature(&sys)));
            }
            if battery {
                let _ = sender.send(Reading::Battery(read_battery(&sys)));
            }
        };
        if thread::Builder::new().name("sensors".into()).spawn(work).is_ok() {
            self.helper = Some(receiver);
        }
    }

    /// Take what the helper found so far, and wait at most this long for the rest.
    pub fn collect(&mut self, patience: Duration) {
        let deadline = Instant::now() + patience;
        while let Some(helper) = &self.helper {
            match helper.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(Reading::Temperature(value)) => {
                    (self.temperature, self.temperature_at) = (value, Some(Instant::now()));
                }
                Ok(Reading::Battery(value)) => {
                    (self.battery, self.battery_at) = (value, Some(Instant::now()));
                }
                Err(RecvTimeoutError::Timeout) => return,
                Err(RecvTimeoutError::Disconnected) => self.helper = None,
            }
        }
    }
}

fn read(folder: &Path, file: &str) -> Option<String> {
    Some(fs::read_to_string(folder.join(file)).ok()?.trim().to_owned())
}

/// The folders in `folder`, in the order of their names.
fn folders(folder: PathBuf) -> Vec<PathBuf> {
    let mut found: Vec<_> =
        fs::read_dir(folder).into_iter().flatten().flatten().map(|it| it.path()).collect();
    found.sort_unstable();
    found
}

/// The processor's temperature in °C, from the best sensor there is.
fn read_temperature(sys: &Path) -> Option<f32> {
    let chips = folders(sys.join("class/hwmon"));
    let from_chip = chips.iter().find_map(|chip| {
        // `Tctl` is higher than the real temperature on some processors, so `Tdie` is better.
        let labels: &[&str] = match read(chip, "name")?.as_str() {
            "coretemp" => &["Package id 0"],
            "k10temp" | "zenpower" => &["Tdie", "Tctl"],
            _ => return None,
        };
        labels.iter().find_map(|label| {
            let number = (1..=8).find(|n| read(chip, &format!("temp{n}_label")).as_deref() == Some(label))?;
            celsius(chip, &format!("temp{number}_input"))
        })
    });
    let zones = folders(sys.join("class/thermal"));
    let from_zone = |kind: &str| {
        let mut zones = zones.iter().filter(|zone| read(zone, "type").as_deref() == Some(kind));
        zones.find_map(|zone| celsius(zone, "temp"))
    };
    from_chip.or_else(|| from_zone("x86_pkg_temp")).or_else(|| from_zone("acpitz"))
}

/// Sensors that are switched off answer with nonsense, such as 0 or -273.
fn celsius(folder: &Path, file: &str) -> Option<f32> {
    let degrees = read(folder, file)?.parse::<f32>().ok()? / 1000.0;
    (1.0..=150.0).contains(&degrees).then_some(degrees)
}

/// All batteries of the laptop as one. A mouse or a headset has a battery too, but that is not the laptop's.
fn read_battery(sys: &Path) -> Option<Battery> {
    let is_battery = |folder: &PathBuf| {
        read(folder, "type").as_deref() == Some("Battery")
            && read(folder, "scope").as_deref() != Some("Device")
            && read(folder, "present").as_deref() != Some("0")
    };
    let (mut now, mut full, mut watts) = (0.0, 0.0, None);
    let (mut percents, mut count) = (0.0, 0.0);
    let mut state = BatteryState::Idle;
    for folder in folders(sys.join("class/power_supply")).iter().filter(|folder| is_battery(folder)) {
        let number = |file: &str| read(folder, file)?.parse::<f32>().ok();
        // The kernel writes millionths. Some laptops give a negative number while discharging.
        let value = |file: &str| Some(number(file)?.abs() / 1e6);
        // Some batteries count in ampere hours instead of watt hours.
        let volts = value("voltage_now");
        let energy = |file: &str| {
            value(&format!("energy_{file}")).or_else(|| Some(value(&format!("charge_{file}"))? * volts?))
        };
        if let (Some(this_now), Some(this_full)) = (energy("now"), energy("full")) {
            now += this_now;
            full += this_full;
        }
        if let Some(percent) = number("capacity") {
            percents += percent;
            count += 1.0;
        }
        if let Some(power) = value("power_now").or_else(|| Some(value("current_now")? * volts?)) {
            watts = Some(watts.unwrap_or(0.0) + power);
        }
        // One that is used counts more than one that waits for its turn.
        match read(folder, "status").as_deref() {
            Some("Discharging") => state = BatteryState::Discharging,
            Some("Charging") if state == BatteryState::Idle => state = BatteryState::Charging,
            _ => {}
        }
    }
    let percent = if full > 0.0 {
        100.0 * now / full
    } else if count > 0.0 {
        percents / count
    } else {
        return None;
    };
    let missing = match state {
        BatteryState::Discharging => now,
        BatteryState::Charging => (full - now).max(0.0),
        BatteryState::Idle => 0.0,
    };
    let hours = watts.filter(|watts| *watts > ENOUGH_POWER && missing > 0.0).map(|watts| missing / watts);
    Some(Battery {
        percent: percent.clamp(0.0, 100.0) as u8,
        state,
        watts,
        left: hours.map(|hours| Duration::from_secs((hours * 3600.0) as u64)),
    })
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;
    use crate::fixture::tree;

    #[test]
    fn prefers_the_processors_own_sensor() {
        let zones = [
            ("class/thermal/thermal_zone0/type", "acpitz\n"),
            ("class/thermal/thermal_zone0/temp", "27800\n"),
            ("class/thermal/thermal_zone1/type", "x86_pkg_temp\n"),
            ("class/thermal/thermal_zone1/temp", "61000\n"),
        ];
        let intel = [
            ("class/hwmon/hwmon1/name", "nvme\n"),
            ("class/hwmon/hwmon1/temp1_label", "Composite\n"),
            ("class/hwmon/hwmon1/temp1_input", "40000\n"),
            ("class/hwmon/hwmon4/name", "coretemp\n"),
            ("class/hwmon/hwmon4/temp1_label", "Package id 0\n"),
            ("class/hwmon/hwmon4/temp1_input", "58500\n"),
            ("class/hwmon/hwmon4/temp2_label", "Core 0\n"),
            ("class/hwmon/hwmon4/temp2_input", "57000\n"),
        ];
        let amd = [
            ("class/hwmon/hwmon2/name", "k10temp\n"),
            ("class/hwmon/hwmon2/temp1_label", "Tctl\n"),
            ("class/hwmon/hwmon2/temp1_input", "82000\n"),
            ("class/hwmon/hwmon2/temp2_label", "Tdie\n"),
            ("class/hwmon/hwmon2/temp2_input", "62000\n"),
        ];
        let read = |files: &[(&str, &str)]| read_temperature(tree(files).path());
        assert_eq!(read(&[&zones[..], &intel].concat()), Some(58.5));
        assert_eq!(read(&[&zones[..], &amd].concat()), Some(62.0));
        assert_eq!(read(&[&zones[..], &amd[..3]].concat()), Some(82.0));
        assert_eq!(read(&zones), Some(61.0));
        assert_eq!(read(&zones[..2]), Some(27.8));
        assert_eq!(read(&[zones[0], (zones[1].0, "-273200\n")]), None);
        assert_eq!(read(&[]), None, "no sensor at all");
    }

    /// Files of a battery, whose numbers are in Wh and W.
    fn battery<'a>(
        name: &str,
        status: &'a str,
        now: &'a str,
        full: &'a str,
        power: &'a str,
    ) -> Vec<(String, &'a str)> {
        [
            ("type", "Battery"),
            ("status", status),
            ("energy_now", now),
            ("energy_full", full),
            ("power_now", power),
        ]
        .map(|(file, text)| (format!("class/power_supply/{name}/{file}"), text))
        .to_vec()
    }

    fn sys(files: &[(String, &str)]) -> TempDir {
        tree(&files.iter().map(|(path, text)| (path.as_str(), *text)).collect::<Vec<_>>())
    }

    #[test]
    fn several_batteries_are_one() {
        let files = [
            battery("BAT0", "Discharging\n", "10000000", "20000000", "12000000"),
            battery("BAT1", "Not charging\n", "20000000", "30000000", "0"),
        ]
        .concat();
        let expected = Battery {
            percent: 60,
            state: BatteryState::Discharging,
            watts: Some(12.0),
            left: Some(Duration::from_secs(9000)),
        };
        assert_eq!(read_battery(sys(&files).path()), Some(expected));
    }

    #[test]
    fn charging_counts_until_full_and_little_power_gives_no_time() {
        let files = battery("BAT0", "Charging", "30000000", "50000000", "40000000");
        let read = read_battery(sys(&files).path()).unwrap();
        assert_eq!((read.state, read.left), (BatteryState::Charging, Some(Duration::from_secs(1800))));
        let files = battery("BAT0", "Discharging", "30000000", "50000000", "400000");
        let read = read_battery(sys(&files).path()).unwrap();
        assert_eq!((read.watts, read.left), (Some(0.4), None));
        let files = battery("BAT0", "Full", "50000000", "50000000", "0");
        let read = read_battery(sys(&files).path()).unwrap();
        assert_eq!((read.percent, read.state, read.left), (100, BatteryState::Idle, None));
    }

    #[test]
    fn ampere_hours_count_with_their_voltage() {
        let folder = "class/power_supply/BAT1";
        let files = [
            ("type", "Battery"),
            ("status", "Discharging"),
            ("charge_now", "2000000"),
            ("charge_full", "4000000"),
            ("current_now", "-1000000"),
            ("voltage_now", "10000000"),
        ]
        .map(|(file, text)| (format!("{folder}/{file}"), text));
        let read = read_battery(sys(&files).path()).unwrap();
        assert_eq!((read.percent, read.watts, read.left), (50, Some(10.0), Some(Duration::from_secs(7200))));
    }

    #[test]
    fn a_mouse_or_a_charger_is_not_the_laptops_battery() {
        let mut mouse = battery("hidpp_battery_0", "Discharging", "1", "2", "3");
        mouse.push(("class/power_supply/hidpp_battery_0/scope".into(), "Device\n"));
        mouse.push(("class/power_supply/AC/type".into(), "Mains\n"));
        assert_eq!(read_battery(sys(&mouse).path()), None);
        assert_eq!(read_battery(sys(&[]).path()), None, "no battery");
        let only_percent = [("type", "Battery"), ("capacity", "83"), ("status", "Unknown")]
            .map(|(file, text)| (format!("class/power_supply/BAT0/{file}"), text));
        assert_eq!(read_battery(sys(&only_percent).path()).map(|it| it.percent), Some(83));
    }

    #[test]
    fn a_helper_brings_the_values_and_is_sent_again_when_they_are_old() {
        let sys = sys(&battery("BAT0", "Full", "50000000", "50000000", "0"));
        let mut sensors = Sensors::new(sys.path());
        sensors.ask();
        sensors.collect(Duration::from_secs(5));
        assert_eq!(sensors.battery.map(|battery| battery.percent), Some(100));
        sensors.ask();
        assert!(sensors.helper.is_none(), "the values are new");

        fs::write(sys.path().join("class/power_supply/BAT0/energy_now"), "25000000").unwrap();
        sensors.battery_at = Instant::now().checked_sub(BATTERY_LASTS);
        sensors.ask();
        sensors.collect(Duration::from_secs(5));
        assert_eq!(sensors.battery.map(|battery| battery.percent), Some(50));
    }

    #[test]
    fn a_slow_helper_is_not_waited_for_and_stays_the_only_one() {
        let mut sensors = Sensors::new(Path::new("/nowhere"));
        let (sender, receiver) = channel();
        sensors.helper = Some(receiver);
        let start = Instant::now();
        sensors.ask();
        sensors.collect(Duration::ZERO);
        assert!(start.elapsed() < Duration::from_millis(5));
        assert!(sensors.helper.is_some());
        sender.send(Reading::Temperature(Some(50.0))).unwrap();
        sensors.collect(Duration::ZERO);
        assert_eq!((sensors.temperature, sensors.helper.is_some()), (Some(50.0), true));
        drop(sender);
        sensors.collect(Duration::ZERO);
        assert!(sensors.helper.is_none());
    }
}
