//! How numbers, times and foreign text are written, the same in the window and in the terminal.

use std::time::{Duration, SystemTime};

const MB: u64 = 1 << 20;
const GB: u64 = 1 << 30;
const TB: u64 = 1 << 40;

/// Bytes for people: `3 MB`, `470 MB`, `4.1 GB`, `16 GB`.
///
/// Units are steps of 1024, as laptops are sold. One digit behind the point below 10 GB, and none for
/// whole numbers.
pub fn bytes(bytes: u64) -> String {
    let megabytes = bytes.saturating_add(MB / 2) / MB;
    match (bytes, megabytes) {
        (0, _) => "0 MB".to_owned(),
        (_, 0) => "<1 MB".to_owned(),
        (_, 1..1000) => format!("{megabytes} MB"),
        _ if bytes < 1000 * GB => format!("{} GB", short(bytes as f64 / GB as f64)),
        _ => format!("{} TB", short(bytes as f64 / TB as f64)),
    }
}

/// Only the number of gigabytes, for sentences such as `Chrome holds 9.2 of your 16 GB`.
pub fn gigabytes(bytes: u64) -> String {
    short(bytes as f64 / GB as f64)
}

/// The number of gigabytes on the laptop's box. Linux keeps a little of the memory for itself, so it
/// reports 15.5 GB on a laptop that was sold with 16.
pub fn installed_gigabytes(total: u64) -> String {
    let next_even = total.div_ceil(2 * GB) * 2 * GB;
    let is_close = total.saturating_mul(100) >= next_even.saturating_mul(88);
    gigabytes(if is_close { next_even } else { total })
}

/// One digit behind the point below 10, and none for whole numbers.
fn short(number: f64) -> String {
    let tenths = (number * 10.0).round() / 10.0;
    if tenths >= 10.0 || tenths.fract() == 0.0 { format!("{number:.0}") } else { format!("{tenths:.1}") }
}

/// Bytes per second for people: `0 KB/s`, `80 KB/s`, `1.2 MB/s`. Anything above 0 but below 1 KB is `<1 KB/s`.
pub fn rate(bytes_per_second: u64) -> String {
    const KB: u64 = 1 << 10;
    match (bytes_per_second, bytes_per_second.saturating_add(KB / 2) / KB) {
        (0, _) => "0 KB/s".to_owned(),
        (_, 0) => "<1 KB/s".to_owned(),
        (_, kilobytes @ 1..1000) => format!("{kilobytes} KB/s"),
        _ if bytes_per_second < 1000 * MB => format!("{} MB/s", short(bytes_per_second as f64 / MB as f64)),
        _ => format!("{} GB/s", short(bytes_per_second as f64 / GB as f64)),
    }
}

/// A length of time with at most two units: `45 s`, `12 min`, `2 h 10 min`, `1 day 3 h`, `3 days`.
pub fn duration(time: Duration) -> String {
    let seconds = time.as_secs();
    let (minutes, hours, days) = (seconds / 60, seconds / 3600, seconds / 86_400);
    match (days, hours, minutes) {
        (0, 0, 0) => format!("{seconds} s"),
        (0, 0, _) => format!("{minutes} min"),
        (0, _, _) if minutes % 60 == 0 => format!("{hours} h"),
        (0, _, _) => format!("{hours} h {} min", minutes % 60),
        (1, 24, _) => "1 day".to_owned(),
        (1, _, _) => format!("1 day {} h", hours % 24),
        _ => format!("{days} days"),
    }
}

/// How long ago something was, with one unit: `just now`, `12 min ago`, `3 h ago`, `yesterday`,
/// `4 days ago`.
pub fn ago(then: SystemTime, now: SystemTime) -> String {
    let seconds = now.duration_since(then).unwrap_or_default().as_secs();
    match seconds {
        0..60 => "just now".to_owned(),
        60..3600 => format!("{} min ago", seconds / 60),
        3600..86_400 => format!("{} h ago", seconds / 3600),
        86_400..172_800 => "yesterday".to_owned(),
        _ => format!("{} days ago", seconds / 86_400),
    }
}

/// A percentage without digits behind the point: `0%`, `2%`, `145%`. Anything above 0 but below 1 is
/// `<1%`.
pub fn percent(percent: f32) -> String {
    if percent > 0.0 && percent < 1.0 { "<1%".to_owned() } else { format!("{:.0}%", percent.max(0.0)) }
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

/// Text from outside, such as a command line or a name in `package.json`, made safe to show.
///
/// Such text can hold line breaks, terminal codes, or marks that turn the reading direction around, and
/// so could fake or hide what Kennel says. They become single spaces.
pub fn one_line(text: &str) -> String {
    let is_unsafe = |character: char| {
        character.is_control()
            || matches!(character, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
    };
    let mut line = String::with_capacity(text.len());
    for word in text.split(|character: char| character.is_whitespace() || is_unsafe(character)) {
        if !word.is_empty() {
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_bytes_the_way_people_say_them() {
        for (number, text) in [
            (0, "0 MB"),
            (4096, "<1 MB"),
            (3 * MB + 10, "3 MB"),
            (470 * MB, "470 MB"),
            (999 * MB + MB / 2 + 1, "1 GB"),
            (1023 * MB, "1 GB"),
            (4 * GB + 100 * MB, "4.1 GB"),
            (9 * GB + 1000 * MB, "10 GB"),
            (16 * GB, "16 GB"),
            (111 * GB + 700 * MB, "112 GB"),
            (1800 * GB, "1.8 TB"),
            (u64::MAX, "16777216 TB"),
        ] {
            assert_eq!(bytes(number), text, "{number}");
        }
    }

    #[test]
    fn writes_speeds() {
        for (number, text) in [
            (0, "0 KB/s"),
            (200, "<1 KB/s"),
            (80 * 1024, "80 KB/s"),
            (1000 * 1024, "1 MB/s"),
            (1_258_291, "1.2 MB/s"),
            (48 * MB, "48 MB/s"),
            (3 * GB / 2, "1.5 GB/s"),
        ] {
            assert_eq!(rate(number), text, "{number}");
        }
    }

    #[test]
    fn knows_the_size_on_the_box() {
        for (megabytes, text) in
            [(15_872, "16"), (7_780, "8"), (31_900, "32"), (13_900, "14"), (5_120, "5"), (16_384, "16")]
        {
            assert_eq!(installed_gigabytes(megabytes * MB), text, "{megabytes}");
        }
        assert_eq!(installed_gigabytes(0), "0");
        assert_eq!(gigabytes(9 * GB + 200 * MB), "9.2");
    }

    #[test]
    fn writes_times_with_at_most_two_units() {
        for (seconds, text) in [
            (0, "0 s"),
            (45, "45 s"),
            (60, "1 min"),
            (12 * 60 + 59, "12 min"),
            (3600, "1 h"),
            (2 * 3600 + 10 * 60, "2 h 10 min"),
            (24 * 3600, "1 day"),
            (27 * 3600, "1 day 3 h"),
            (3 * 86_400 + 3600, "3 days"),
        ] {
            assert_eq!(duration(Duration::from_secs(seconds)), text, "{seconds}");
        }
    }

    #[test]
    fn says_how_long_ago_something_was() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(10 * 86_400);
        for (seconds, text) in [
            (0, "just now"),
            (59, "just now"),
            (12 * 60, "12 min ago"),
            (3 * 3600 + 5, "3 h ago"),
            (30 * 3600, "yesterday"),
            (4 * 86_400, "4 days ago"),
        ] {
            assert_eq!(ago(now - Duration::from_secs(seconds), now), text, "{seconds}");
        }
        assert_eq!(ago(now + Duration::from_secs(5), now), "just now", "a clock that was set back");
    }

    #[test]
    fn writes_percentages() {
        for (number, text) in [(0.0, "0%"), (0.2, "<1%"), (1.6, "2%"), (145.2, "145%"), (-1.0, "0%")] {
            assert_eq!(percent(number), text, "{number}");
        }
    }

    #[test]
    fn makes_foreign_text_safe_to_show() {
        assert_eq!(one_line("npm  run\tdev\n"), "npm run dev");
        assert_eq!(one_line("\u{1b}[2Jweb\u{7}"), "[2Jweb");
        assert_eq!(one_line("web\u{202e}exe"), "web exe");
        assert_eq!(one_line("کام کی ایپ"), "کام کی ایپ");
        assert_eq!(one_line(" \r\n "), "");
    }
}
