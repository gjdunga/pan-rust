//! Newsgroup name type.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// The name of a Newsgroup, for example `comp.lang.rust`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct NewsgroupName(String);

impl NewsgroupName {
    /// Make a Newsgroup name. The name cannot be empty, cannot start or end
    /// with '.', cannot have two dots in a row, and cannot have whitespace or
    /// control characters.
    pub fn new(value: impl Into<String>) -> Result<Self, NewsgroupNameError> {
        let value = value.into();
        if value.is_empty() {
            return Err(NewsgroupNameError::Empty);
        }
        if value.starts_with('.') || value.ends_with('.') || value.contains("..") {
            return Err(NewsgroupNameError::InvalidDots);
        }
        if value.bytes().any(|b| b <= b' ' || b == 0x7f) {
            return Err(NewsgroupNameError::InvalidCharacter);
        }
        Ok(NewsgroupName(value))
    }

    /// The name text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for NewsgroupName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl FromStr for NewsgroupName {
    type Err = NewsgroupNameError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::new(s)
    }
}

impl TryFrom<String> for NewsgroupName {
    type Error = NewsgroupNameError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

/// The error for a Newsgroup name that is not valid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewsgroupNameError {
    Empty,
    InvalidDots,
    InvalidCharacter,
}

impl fmt::Display for NewsgroupNameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            NewsgroupNameError::Empty => "Newsgroup name cannot be empty",
            NewsgroupNameError::InvalidDots => {
                "Newsgroup name cannot start or end with '.' or have '..'"
            }
            NewsgroupNameError::InvalidCharacter => {
                "Newsgroup name cannot have whitespace or control characters"
            }
        };
        f.write_str(text)
    }
}

impl std::error::Error for NewsgroupNameError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_newsgroup_names() {
        for name in [
            "comp.lang.rust",
            "alt.binaries.test",
            "misc.test",
            "news.software.readers",
        ] {
            let group: NewsgroupName = name.parse().unwrap();
            assert_eq!(group.as_str(), name);
            assert_eq!(group.to_string(), name);
            assert_eq!(NewsgroupName::try_from(name.to_string()).unwrap(), group);
        }
    }

    #[test]
    fn invalid_newsgroup_names() {
        let cases = [
            ("", NewsgroupNameError::Empty),
            (".comp.lang.rust", NewsgroupNameError::InvalidDots),
            ("comp.lang.rust.", NewsgroupNameError::InvalidDots),
            ("comp..lang", NewsgroupNameError::InvalidDots),
            ("comp lang", NewsgroupNameError::InvalidCharacter),
            ("comp.lang.rust\n", NewsgroupNameError::InvalidCharacter),
            ("comp.lang.rust\t", NewsgroupNameError::InvalidCharacter),
        ];
        for (name, err) in cases {
            assert_eq!(name.parse::<NewsgroupName>(), Err(err), "input: {name:?}");
        }
    }
}
