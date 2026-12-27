//! Turns facts into what the window shows. Everything in here is pure, so it can be tested without a window.

pub mod entries;
pub mod memory;
pub mod ports;
pub mod readings;
pub mod search;

use kennel_core::words::one_line;

/// A command as people type it, on one line.
///
/// The typeface pulls two hyphens together until they look like one long dash. A mark that can't be seen
/// keeps `--port` readable.
pub fn command(text: &str) -> String {
    one_line(text).replace("--", "-\u{200c}-")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_two_hyphens_of_an_option_apart() {
        assert_eq!(command("vite  --port 80\n"), "vite -\u{200c}-port 80");
    }
}
