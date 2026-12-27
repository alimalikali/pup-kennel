use std::{fmt, num::NonZeroU16, str::FromStr};

use serde::{Deserialize, Serialize};

/// A TCP port that a program can listen on (1 to 65535).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "u16", into = "u16")]
pub struct Port(NonZeroU16);

/// The text or number is not a port between 1 and 65535.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("A port is a number between 1 and 65535")]
pub struct InvalidPort;

impl Port {
    /// The number as a plain integer.
    pub const fn get(self) -> u16 {
        self.0.get()
    }
}

impl TryFrom<u16> for Port {
    type Error = InvalidPort;

    fn try_from(number: u16) -> Result<Self, Self::Error> {
        NonZeroU16::new(number).map(Self).ok_or(InvalidPort)
    }
}

impl From<Port> for u16 {
    fn from(port: Port) -> Self {
        port.get()
    }
}

impl FromStr for Port {
    type Err = InvalidPort;

    /// Accepts `3000` and `:3000`, the two ways people write a port.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let text = text.trim();
        let digits = text.strip_prefix(':').unwrap_or(text);
        if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(InvalidPort);
        }
        digits.parse::<u16>().map_err(|_| InvalidPort)?.try_into()
    }
}

impl fmt::Display for Port {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_two_ways_people_write_a_port() {
        assert_eq!("3000".parse::<Port>().unwrap().get(), 3000);
        assert_eq!(" :5173 ".parse::<Port>().unwrap().get(), 5173);
    }

    #[test]
    fn refuses_everything_else() {
        for text in ["", ":", "0", "65536", "-1", "+80", "3000a", "localhost:3000", "３０００"] {
            assert_eq!(text.parse::<Port>(), Err(InvalidPort), "{text:?}");
        }
    }
}
