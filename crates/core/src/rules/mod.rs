//! Pure rules: the same facts always give the same answer.

mod app_names;
mod commands;
mod facts;
mod groups;
mod guests;
mod headline;
mod holders;
mod look;
mod names;
mod ports;
mod programs;
mod projects;
mod strays;
mod sums;
mod tree;

pub(crate) use facts::app_processes;
pub use facts::{Facts, assemble};
pub(crate) use groups::AppProcesses;
pub(crate) use guests::guests;
pub use headline::sentences;
pub(crate) use ports::is_for_visitors;
pub(crate) use projects::is_in_containers;
pub use tree::with_descendants;

#[cfg(test)]
mod tests;
