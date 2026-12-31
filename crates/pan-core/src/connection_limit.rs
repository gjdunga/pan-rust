//! Connection Limit for one Server (ADR 0015).
//!
//! The limit is the maximum number of NNTP connections pan-rs opens to a
//! Server at the same time. It must be at least 1. The default is 4.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// The maximum number of NNTP connections to one Server at the same time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "u16")]
pub struct ConnectionLimit(u16);

impl ConnectionLimit {
    /// The default Connection Limit.
    pub const DEFAULT: ConnectionLimit = ConnectionLimit(4);

    /// Make a Connection Limit. Zero is not valid.
    pub const fn new(value: u16) -> Option<Self> {
        if value == 0 {
            None
        } else {
            Some(ConnectionLimit(value))
        }
    }

    /// The limit as a number.
    pub const fn get(self) -> u16 {
        self.0
    }
}

impl Default for ConnectionLimit {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl fmt::Display for ConnectionLimit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// The error for a Connection Limit value that is not valid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidConnectionLimit;

impl fmt::Display for InvalidConnectionLimit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Connection Limit must be at least 1")
    }
}

impl std::error::Error for InvalidConnectionLimit {}

impl TryFrom<u16> for ConnectionLimit {
    type Error = InvalidConnectionLimit;

    fn try_from(value: u16) -> Result<Self, Self::Error> {
        Self::new(value).ok_or(InvalidConnectionLimit)
    }
}

impl FromStr for ConnectionLimit {
    type Err = InvalidConnectionLimit;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        s.trim()
            .parse::<u16>()
            .map_err(|_| InvalidConnectionLimit)
            .and_then(ConnectionLimit::try_from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_four() {
        assert_eq!(ConnectionLimit::default(), ConnectionLimit(4));
        assert_eq!(ConnectionLimit::DEFAULT.get(), 4);
    }

    #[test]
    fn zero_is_invalid() {
        assert_eq!(ConnectionLimit::new(0), None);
        assert_eq!(ConnectionLimit::try_from(0), Err(InvalidConnectionLimit));
        assert_eq!("0".parse::<ConnectionLimit>(), Err(InvalidConnectionLimit));
    }

    #[test]
    fn parses_valid_limits() {
        assert_eq!("1".parse::<ConnectionLimit>().unwrap().get(), 1);
        assert_eq!("60".parse::<ConnectionLimit>().unwrap().get(), 60);
        assert_eq!(
            " 8 ".parse::<ConnectionLimit>().unwrap(),
            ConnectionLimit(8)
        );
        assert_eq!(ConnectionLimit::try_from(60).unwrap().to_string(), "60");
        assert_eq!(
            "abc".parse::<ConnectionLimit>(),
            Err(InvalidConnectionLimit)
        );
        assert_eq!("-1".parse::<ConnectionLimit>(), Err(InvalidConnectionLimit));
        assert_eq!(
            "70000".parse::<ConnectionLimit>(),
            Err(InvalidConnectionLimit)
        );
    }
}
