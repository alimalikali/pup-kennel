//! Runs projects as systemd user services, without root and without a daemon, and ends processes that
//! Kennel did not start.

mod cgroup;
mod log;
mod names;
mod screen;
mod terminator;

pub use terminator::PidfdTerminator;
