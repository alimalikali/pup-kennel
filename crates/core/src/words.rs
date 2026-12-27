//! How numbers and times are written, the same in the window and in the terminal.

use std::time::{Duration, SystemTime};

/// Bytes for people: `3 MB`, `470 MB`, `4.1 GB`, `16 GB`.
///
/// Units are steps of 1024, as laptops are sold. One digit behind the point below 10 GB, and none for
/// whole numbers.
pub fn bytes(_bytes: u64) -> String {
    todo!("words")
}

/// A length of time with at most two units: `45 s`, `12 min`, `2 h 10 min`, `3 days`.
pub fn duration(_time: Duration) -> String {
    todo!("words")
}

/// How long ago something was, with one unit: `just now`, `12 min ago`, `3 h ago`, `yesterday`,
/// `4 days ago`.
pub fn ago(_then: SystemTime, _now: SystemTime) -> String {
    todo!("words")
}

/// A percentage without digits behind the point: `0%`, `2%`, `145%`. Anything above 0 but below 1 is
/// `<1%`.
pub fn percent(_percent: f32) -> String {
    todo!("words")
}

/// Why a run ended, as part of a sentence: `exit code 1`, `ended by signal 9`, `the laptop ran out of
/// memory`.
pub fn exit_reason(reason: &crate::ExitReason) -> String {
    match reason {
        crate::ExitReason::Code(code) => format!("exit code {code}"),
        crate::ExitReason::Signal(signal) => format!("ended by signal {signal}"),
        crate::ExitReason::OutOfMemory => "the laptop ran out of memory".to_owned(),
        crate::ExitReason::Other(text) => text.clone(),
    }
}
