//! What `kennel doctor` says about running projects on this laptop.

use kennel_core::{Check, paths::Paths};

/// Whether this laptop can run projects and let them sleep.
pub fn checks(_paths: &Paths) -> Vec<Check> {
    Vec::new()
}
