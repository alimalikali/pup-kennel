//! Runs projects as systemd user services, without root and without a daemon, and ends processes that
//! Kennel did not start.

mod attendance;
mod cgroup;
mod environment;
mod kept;
mod log;
mod login;
mod names;
mod screen;
mod shell;
mod stat;
mod terminator;

pub use attendance::WatcherLock;
pub use terminator::PidfdTerminator;
