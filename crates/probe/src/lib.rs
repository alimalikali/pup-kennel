//! Reads processes, ports and laptop numbers straight from the Linux kernel, without starting other
//! programs and without root.

mod agent;
mod cgroups;
mod checks;
mod details;
mod files;
#[cfg(test)]
mod fixture;
mod holders;
mod machine;
mod net_files;
mod probe;
mod processes;
mod room;
mod sensors;
mod sock_diag;
mod sockets;
mod stat;
mod ticks;
mod visits;

pub use checks::checks;
pub use probe::KernelProbe;
pub use visits::KernelVisitSensor;

/// The user who runs this program.
pub fn current_uid() -> u32 {
    rustix::process::getuid().as_raw()
}
