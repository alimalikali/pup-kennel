//! Pure rules: the same facts always give the same answer.

mod facts;
mod names;
mod tree;

pub use facts::{Facts, assemble};
pub use tree::with_descendants;

#[cfg(test)]
mod tests;
