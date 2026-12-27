//! The kernel notes the start of a process in clock ticks since the laptop was switched on.

use std::time::{Duration, SystemTime};

use rustix::{
    param::clock_ticks_per_second,
    time::{ClockId, clock_gettime},
};

fn uptime() -> Duration {
    let time = clock_gettime(ClockId::Boottime);
    Duration::new(time.tv_sec.max(0) as u64, time.tv_nsec as u32)
}

/// How long ago something happened.
pub fn age(start_ticks: u64) -> Duration {
    let start = Duration::from_millis(start_ticks.saturating_mul(1000) / clock_ticks_per_second().max(1));
    uptime().saturating_sub(start)
}

/// When something happened.
pub fn moment(start_ticks: u64) -> SystemTime {
    SystemTime::now() - age(start_ticks)
}

/// The number of ticks until now.
#[cfg(test)]
pub fn since_boot() -> u64 {
    uptime().as_millis() as u64 * clock_ticks_per_second() / 1000
}
