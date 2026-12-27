//! Runs projects as systemd user services, without root and without a daemon, and ends processes that
//! Kennel did not start.

mod attendance;
mod bus;
mod cgroup;
mod checks;
mod containers;
mod environment;
mod follow;
mod kept;
mod log;
mod login;
mod memory;
mod names;
mod screen;
mod shell;
mod stat;
mod supervisor;
mod terminator;
mod unit;

pub use attendance::WatcherLock;
pub use checks::checks;
pub use follow::LogFollower;
pub use supervisor::SystemdSupervisor;
pub use terminator::PidfdTerminator;
