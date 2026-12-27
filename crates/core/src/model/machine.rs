use std::time::Duration;

/// How busy the whole laptop is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Machine {
    /// Number of processor cores (threads, as Linux counts them).
    pub cores: u16,
    /// Processor use of the whole laptop since the previous refresh, 0 to 100.
    pub cpu: f32,
    /// Main memory. `used` is what programs hold; the file cache counts as free.
    pub memory: Usage,
    /// Swap. `total` is 0 when the laptop has none.
    pub swap: Usage,
    /// How much work had to wait in the last ten seconds.
    pub pressure: Pressure,
    /// The disk that holds the home folder.
    pub disk: Usage,
    /// Disk traffic since the previous refresh.
    pub disk_traffic: Throughput,
    /// Network traffic since the previous refresh, without the laptop talking to itself.
    pub network: Throughput,
    /// The processor's temperature in °C, if there is a sensor.
    pub temperature: Option<f32>,
    /// The battery, if there is one.
    pub battery: Option<Battery>,
}

/// A part of a whole, in bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    /// Bytes in use.
    pub used: u64,
    /// Bytes in total.
    pub total: u64,
}

impl Usage {
    /// Bytes that are left.
    pub const fn free(self) -> u64 {
        self.total.saturating_sub(self.used)
    }

    /// The used part from 0.0 to 1.0. 0.0 when there is no total.
    pub fn share(self) -> f32 {
        if self.total == 0 { 0.0 } else { self.used as f32 / self.total as f32 }
    }
}

/// Share of the last ten seconds in which some work had to wait, in percent.
///
/// Linux calls this pressure stall information. Unlike "memory used", it says whether the laptop
/// really struggles.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pressure {
    /// Waiting for a free processor core.
    pub cpu: f32,
    /// Waiting for memory.
    pub memory: f32,
    /// Waiting for the disk.
    pub io: f32,
}

/// Bytes per second in two directions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Throughput {
    /// Read from the disk, or received from the network.
    pub incoming: u64,
    /// Written to the disk, or sent to the network.
    pub outgoing: u64,
}

/// The laptop's battery.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Battery {
    /// Charge, 0 to 100.
    pub percent: u8,
    /// What it is doing.
    pub state: BatteryState,
    /// Power flowing in or out, in watts.
    pub watts: Option<f32>,
    /// Time until empty while discharging, or until full while charging.
    pub left: Option<Duration>,
}

/// What a battery is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BatteryState {
    /// Running on battery.
    Discharging,
    /// Plugged in and filling up.
    Charging,
    /// Plugged in, and full or held at a charge limit.
    Idle,
}
