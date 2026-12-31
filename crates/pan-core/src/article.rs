//! An Article: Header Block, Message-ID, and body bytes.

use std::fmt;

use crate::headers::{HeaderError, Headers};
use crate::message_id::{MessageId, MessageIdError};

/// A Usenet article. The Message-ID always comes from the Header Block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Article {
    message_id: MessageId,
    headers: Headers,
    body: Vec<u8>,
}

impl Article {
    /// Make an article from a Header Block and a body. The Message-ID comes
    /// from the `Message-ID` header. A missing, repeated, or invalid value is
    /// an error.
    pub fn new(headers: Headers, body: impl Into<Vec<u8>>) -> Result<Self, ArticleError> {
        let message_id: MessageId = {
            let mut values = headers
                .iter()
                .filter(|h| h.name().eq_ignore_ascii_case("Message-ID"))
                .map(|h| h.value());
            let Some(value) = values.next() else {
                return Err(ArticleError::MissingMessageId);
            };
            if values.next().is_some() {
                return Err(ArticleError::MultipleMessageIds);
            }
            value.parse().map_err(ArticleError::MessageId)?
        };
        Ok(Article {
            message_id,
            headers,
            body: body.into(),
        })
    }

    /// Parse raw article bytes. The Header Block ends at the first empty line;
    /// the rest is the body. Header lines must be UTF-8 text. The body stays
    /// byte-exact.
    pub fn parse(raw: &[u8]) -> Result<Self, ArticleError> {
        let (header_bytes, body) = split_article(raw)?;
        let header_text =
            std::str::from_utf8(header_bytes).map_err(|_| ArticleError::InvalidHeaderEncoding)?;
        let headers = Headers::parse(header_text)?;
        Article::new(headers, body.to_vec())
    }

    /// The Message-ID from the Header Block.
    pub fn message_id(&self) -> &MessageId {
        &self.message_id
    }

    /// The Header Block.
    pub fn headers(&self) -> &Headers {
        &self.headers
    }

    /// The raw article body bytes.
    pub fn body(&self) -> &[u8] {
        &self.body
    }
}

fn split_article(raw: &[u8]) -> Result<(&[u8], &[u8]), ArticleError> {
    let mut pos = 0;
    while pos < raw.len() {
        let line_start = pos;
        let Some(rel) = raw[pos..].iter().position(|&b| b == b'\n') else {
            break;
        };
        let nl = pos + rel;
        let line = &raw[line_start..nl];
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.is_empty() {
            return Ok((&raw[..line_start], &raw[nl + 1..]));
        }
        pos = nl + 1;
    }
    Err(ArticleError::MissingBodySeparator)
}

/// The error for an Article that cannot be built or parsed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArticleError {
    MissingBodySeparator,
    InvalidHeaderEncoding,
    Header(HeaderError),
    MissingMessageId,
    MultipleMessageIds,
    MessageId(MessageIdError),
}

impl fmt::Display for ArticleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ArticleError::MissingBodySeparator => {
                f.write_str("article has no empty line between Header Block and body")
            }
            ArticleError::InvalidHeaderEncoding => f.write_str("Header Block is not valid UTF-8"),
            ArticleError::Header(err) => write!(f, "invalid Header Block: {err}"),
            ArticleError::MissingMessageId => f.write_str("article has no Message-ID header"),
            ArticleError::MultipleMessageIds => {
                f.write_str("article has more than one Message-ID header")
            }
            ArticleError::MessageId(err) => write!(f, "invalid Message-ID: {err}"),
        }
    }
}

impl std::error::Error for ArticleError {}

impl From<HeaderError> for ArticleError {
    fn from(value: HeaderError) -> Self {
        ArticleError::Header(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::Header;

    fn sample_headers() -> Headers {
        let mut headers = Headers::new();
        headers.push(Header::new("Subject", "test").unwrap());
        headers.push(Header::new("Message-ID", "<a@b.c>").unwrap());
        headers
    }

    #[test]
    fn new_derives_message_id_from_headers() {
        let article = Article::new(sample_headers(), b"body").unwrap();
        assert_eq!(article.message_id().as_str(), "<a@b.c>");
        assert_eq!(article.headers().get("subject"), Some("test"));
        assert_eq!(article.body(), b"body");
    }

    #[test]
    fn new_rejects_bad_message_ids() {
        assert_eq!(
            Article::new(Headers::new(), b"body").err(),
            Some(ArticleError::MissingMessageId)
        );

        let mut missing = Headers::new();
        missing.push(Header::new("Subject", "no id").unwrap());
        assert_eq!(
            Article::new(missing, b"body").err(),
            Some(ArticleError::MissingMessageId)
        );

        let mut bad = Headers::new();
        bad.push(Header::new("Message-ID", "not-an-id").unwrap());
        assert_eq!(
            Article::new(bad, b"body").err(),
            Some(ArticleError::MessageId(MessageIdError::MissingBrackets))
        );

        let mut twice = sample_headers();
        twice.push(Header::new("Message-ID", "<second@b.c>").unwrap());
        assert_eq!(
            Article::new(twice, b"body").err(),
            Some(ArticleError::MultipleMessageIds)
        );
    }

    #[test]
    fn parse_crlf_article_keeps_body_bytes() {
        let raw = b"From: a@b.c\r\nSubject: hi\r\nMessage-ID: <a@b.c>\r\n\r\nbody\r\nline two\r\n";
        let article = Article::parse(raw).unwrap();
        assert_eq!(article.message_id().as_str(), "<a@b.c>");
        assert_eq!(article.headers().get("subject"), Some("hi"));
        assert_eq!(article.body(), b"body\r\nline two\r\n");
    }

    #[test]
    fn parse_lf_article_with_empty_body() {
        let raw = b"Message-ID: <a@b.c>\nSubject: x\n\n";
        let article = Article::parse(raw).unwrap();
        assert_eq!(article.message_id().as_str(), "<a@b.c>");
        assert_eq!(article.body(), b"");
    }

    #[test]
    fn parse_rejects_bad_articles() {
        assert_eq!(
            Article::parse(b"Message-ID: <a@b.c>\nSubject: x\n").err(),
            Some(ArticleError::MissingBodySeparator)
        );
        assert_eq!(
            Article::parse(b"Subject: x\n\nbody").err(),
            Some(ArticleError::MissingMessageId)
        );
        assert_eq!(
            Article::parse(b"bad line\n\nbody").err(),
            Some(ArticleError::Header(HeaderError::MissingColon))
        );
        assert_eq!(
            Article::parse(b"Message-ID: <a@b.c>\n\xff\n\nbody").err(),
            Some(ArticleError::InvalidHeaderEncoding)
        );
        assert_eq!(
            Article::parse(b"\nbody").err(),
            Some(ArticleError::MissingMessageId)
        );
    }
}
