//! Usenet Message-ID type.
//!
//! A Message-ID is the identifier of an Article that is the same on every
//! Server. It has the form `<id-left@id-right>`.

use std::fmt;
use std::str::FromStr;

/// A Message-ID, with angle brackets, for example `<abc@example.org>`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MessageId(String);

impl MessageId {
    /// Make a Message-ID from a string with angle brackets.
    pub fn new(value: impl Into<String>) -> Result<Self, MessageIdError> {
        let value = value.into();
        let bytes = value.as_bytes();
        if bytes.first() != Some(&b'<') || bytes.last() != Some(&b'>') {
            return Err(MessageIdError::MissingBrackets);
        }
        let inner = &value[1..value.len() - 1];
        if inner.is_empty() {
            return Err(MessageIdError::Empty);
        }
        if inner.bytes().any(|b| b <= b' ' || b == 0x7f) {
            return Err(MessageIdError::InvalidCharacter);
        }
        if inner.bytes().any(|b| b == b'<' || b == b'>') {
            return Err(MessageIdError::InvalidCharacter);
        }
        let Some((left, right)) = inner.split_once('@') else {
            return Err(MessageIdError::MissingAt);
        };
        if left.is_empty() || right.is_empty() || right.contains('@') {
            return Err(MessageIdError::InvalidAt);
        }
        Ok(MessageId(value))
    }

    /// The Message-ID text, with angle brackets.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for MessageId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl FromStr for MessageId {
    type Err = MessageIdError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::new(s)
    }
}

impl TryFrom<String> for MessageId {
    type Error = MessageIdError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

/// The error for a Message-ID that is not valid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageIdError {
    MissingBrackets,
    Empty,
    InvalidCharacter,
    MissingAt,
    InvalidAt,
}

impl fmt::Display for MessageIdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            MessageIdError::MissingBrackets => "Message-ID must start with '<' and end with '>'",
            MessageIdError::Empty => "Message-ID cannot be empty",
            MessageIdError::InvalidCharacter => "Message-ID has an invalid character",
            MessageIdError::MissingAt => "Message-ID must contain '@'",
            MessageIdError::InvalidAt => "Message-ID must have text on each side of one '@'",
        };
        f.write_str(text)
    }
}

impl std::error::Error for MessageIdError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_message_ids() {
        for text in [
            "<abc@example.org>",
            "<123.456@news.example.net>",
            "<a+b=c@sub.example>",
        ] {
            let id: MessageId = text.parse().unwrap();
            assert_eq!(id.as_str(), text);
            assert_eq!(id.to_string(), text);
            assert_eq!(MessageId::try_from(text.to_string()).unwrap(), id);
        }
    }

    #[test]
    fn invalid_message_ids() {
        let cases = [
            ("abc@example.org", MessageIdError::MissingBrackets),
            ("<abc@example.org", MessageIdError::MissingBrackets),
            ("<>", MessageIdError::Empty),
            ("<abc>", MessageIdError::MissingAt),
            ("<@example.org>", MessageIdError::InvalidAt),
            ("<abc@>", MessageIdError::InvalidAt),
            ("<a@b@c>", MessageIdError::InvalidAt),
            ("<a b@example.org>", MessageIdError::InvalidCharacter),
            ("<a@b\tc>", MessageIdError::InvalidCharacter),
            ("<a@b\n>", MessageIdError::InvalidCharacter),
            ("<a<b@example.org>", MessageIdError::InvalidCharacter),
        ];
        for (text, err) in cases {
            assert_eq!(text.parse::<MessageId>(), Err(err), "input: {text:?}");
        }
    }
}
