//! Article header block types.
//!
//! A header has a field name and a value. A header block has one or more
//! headers. Continuation lines that start with a space or a tab belong to the
//! header above them and are unfolded.

use std::fmt;

/// One article header.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Header {
    name: String,
    value: String,
}

impl Header {
    /// Make a header. The name must be a valid field name and the value must
    /// not contain a line break.
    pub fn new(name: impl Into<String>, value: impl Into<String>) -> Result<Self, HeaderError> {
        let name = name.into();
        let value = value.into();
        if !valid_field_name(&name) {
            return Err(HeaderError::InvalidName);
        }
        if value.bytes().any(|b| b == b'\r' || b == b'\n' || b == 0) {
            return Err(HeaderError::InvalidValue);
        }
        Ok(Header {
            name,
            value: value.trim().to_string(),
        })
    }

    /// The field name, for example `Subject`.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The unfolded field value.
    pub fn value(&self) -> &str {
        &self.value
    }
}

fn valid_field_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| (33..=57).contains(&b) || (59..=126).contains(&b))
}

/// An ordered block of article headers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Headers {
    items: Vec<Header>,
}

impl Headers {
    /// Make an empty header block.
    pub fn new() -> Self {
        Self::default()
    }

    /// Parse a header block. The block stops at the first empty line.
    pub fn parse(block: &str) -> Result<Self, HeaderError> {
        let mut headers = Headers::new();
        let mut current: Option<(String, String)> = None;

        for raw_line in block.lines() {
            let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
            if line.is_empty() {
                break;
            }
            if let Some(first) = line.as_bytes().first() {
                if *first == b' ' || *first == b'\t' {
                    let Some((name, value)) = current.take() else {
                        return Err(HeaderError::ContinuationWithoutHeader);
                    };
                    let trimmed = line.trim();
                    let value = if trimmed.is_empty() || value.is_empty() {
                        format!("{value}{trimmed}")
                    } else {
                        format!("{value} {trimmed}")
                    };
                    current = Some((name, value));
                    continue;
                }
            }

            if let Some((name, value)) = current.take() {
                headers.push(Header::new(name, value)?);
            }

            let Some((name, value)) = line.split_once(':') else {
                return Err(HeaderError::MissingColon);
            };
            if !valid_field_name(name) {
                return Err(HeaderError::InvalidName);
            }
            current = Some((name.to_string(), value.to_string()));
        }

        if let Some((name, value)) = current.take() {
            headers.push(Header::new(name, value)?);
        }
        Ok(headers)
    }

    /// Add a header to the end of the block.
    pub fn push(&mut self, header: Header) {
        self.items.push(header);
    }

    /// Number of headers.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// True when the block has no headers.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Get the first header with this name. The name match is
    /// case-insensitive.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.items
            .iter()
            .find(|h| h.name.eq_ignore_ascii_case(name))
            .map(Header::value)
    }

    /// Iterate over the headers in order.
    pub fn iter(&self) -> impl Iterator<Item = &Header> {
        self.items.iter()
    }
}

impl<'a> IntoIterator for &'a Headers {
    type Item = &'a Header;
    type IntoIter = std::slice::Iter<'a, Header>;

    fn into_iter(self) -> Self::IntoIter {
        self.items.iter()
    }
}

impl fmt::Display for Headers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for header in &self.items {
            writeln!(f, "{}: {}", header.name, header.value)?;
        }
        Ok(())
    }
}

/// The error for a header that is not valid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeaderError {
    InvalidName,
    InvalidValue,
    MissingColon,
    ContinuationWithoutHeader,
}

impl fmt::Display for HeaderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            HeaderError::InvalidName => "header name is not valid",
            HeaderError::InvalidValue => "header value has a line break",
            HeaderError::MissingColon => "header line has no ':'",
            HeaderError::ContinuationWithoutHeader => "continuation line has no header above it",
        };
        f.write_str(text)
    }
}

impl std::error::Error for HeaderError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_validates_name_and_value() {
        let header = Header::new("Subject", "  hello world  ").unwrap();
        assert_eq!(header.name(), "Subject");
        assert_eq!(header.value(), "hello world");
        assert_eq!(Header::new("", "x"), Err(HeaderError::InvalidName));
        assert_eq!(Header::new("Bad Name", "x"), Err(HeaderError::InvalidName));
        assert_eq!(Header::new("X:Y", "x"), Err(HeaderError::InvalidName));
        assert_eq!(
            Header::new("Subject", "a\nb"),
            Err(HeaderError::InvalidValue)
        );
        assert_eq!(
            Header::new("Subject", "a\r\nb"),
            Err(HeaderError::InvalidValue)
        );
    }

    #[test]
    fn parse_unfolds_and_looks_up_case_insensitively() {
        let block = "From: Alice <alice@example.org>\r\n\
                     Subject: a long\r\n\
                     \tsubject line\r\n\
                     Message-ID: <abc@example.org>\r\n\
                     \r\n\
                     body text\r\n";
        let headers = Headers::parse(block).unwrap();
        assert_eq!(headers.len(), 3);
        assert_eq!(headers.get("from"), Some("Alice <alice@example.org>"));
        assert_eq!(headers.get("SUBJECT"), Some("a long subject line"));
        assert_eq!(headers.get("Message-ID"), Some("<abc@example.org>"));
        assert_eq!(headers.get("Xref"), None);
        assert_eq!(
            headers.iter().map(Header::name).collect::<Vec<_>>(),
            vec!["From", "Subject", "Message-ID"]
        );
    }

    #[test]
    fn parse_accepts_empty_value() {
        let headers = Headers::parse("X-Empty:\nX-One: 1\n").unwrap();
        assert_eq!(headers.get("x-empty"), Some(""));
        assert_eq!(headers.get("x-one"), Some("1"));
    }

    #[test]
    fn parse_rejects_bad_blocks() {
        assert_eq!(
            Headers::parse("no colon here\n"),
            Err(HeaderError::MissingColon)
        );
        assert_eq!(
            Headers::parse(" continuation first\n"),
            Err(HeaderError::ContinuationWithoutHeader)
        );
        assert_eq!(
            Headers::parse("Bad Name: value\n"),
            Err(HeaderError::InvalidName)
        );
    }

    #[test]
    fn display_writes_one_header_per_line() {
        let mut headers = Headers::new();
        headers.push(Header::new("Subject", "hi").unwrap());
        headers.push(Header::new("Lines", "1").unwrap());
        assert_eq!(headers.to_string(), "Subject: hi\nLines: 1\n");
    }
}
