//! Pure rules: the same facts always give the same answer.

mod app_names;
mod commands;
mod facts;
mod groups;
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

pub use facts::{Facts, assemble};
pub use headline::sentences;
pub(crate) use ports::is_for_visitors;
pub use tree::with_descendants;

#[cfg(test)]
mod tests;
