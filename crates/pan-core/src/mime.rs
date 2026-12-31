//! MIME and text decode: base64, quoted-printable, multipart, and charsets.

use std::fmt;

use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
use base64::Engine as _;
use encoding_rs::Encoding;

use crate::headers::{HeaderError, Headers};

/// The error for MIME and text decode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MimeError {
    InvalidBase64(String),
    InvalidQuotedPrintable,
    UnsupportedCharset(String),
    InvalidTransferEncoding(String),
    Header(HeaderError),
    InvalidHeaderEncoding,
    MissingSeparator,
    MissingBoundary,
}

impl fmt::Display for MimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MimeError::InvalidBase64(text) => write!(f, "invalid base64: {text}"),
            MimeError::InvalidQuotedPrintable => f.write_str("invalid quoted-printable text"),
            MimeError::UnsupportedCharset(name) => write!(f, "unsupported charset '{name}'"),
            MimeError::InvalidTransferEncoding(name) => {
                write!(f, "unsupported transfer encoding '{name}'")
            }
            MimeError::Header(err) => write!(f, "invalid part header: {err}"),
            MimeError::InvalidHeaderEncoding => f.write_str("part header is not valid UTF-8"),
            MimeError::MissingSeparator => {
                f.write_str("part has no empty line between headers and body")
            }
            MimeError::MissingBoundary => f.write_str("multipart body has no closing boundary"),
        }
    }
}

impl std::error::Error for MimeError {}

impl From<HeaderError> for MimeError {
    fn from(value: HeaderError) -> Self {
        MimeError::Header(value)
    }
}

/// Decode base64 text, ignoring ASCII whitespace. Missing padding is accepted.
pub fn decode_base64(input: &[u8]) -> Result<Vec<u8>, MimeError> {
    let clean: Vec<u8> = input
        .iter()
        .copied()
        .filter(|byte| !byte.is_ascii_whitespace())
        .collect();
    if clean.is_empty() {
        return Ok(Vec::new());
    }
    let decoded = if clean.len() % 4 == 0 {
        STANDARD.decode(&clean)
    } else if clean.len() % 4 == 1 {
        return Err(MimeError::InvalidBase64("bad length".to_string()));
    } else {
        STANDARD_NO_PAD.decode(&clean)
    };
    decoded.map_err(|err| MimeError::InvalidBase64(err.to_string()))
}

/// Decode quoted-printable body bytes. A `=` at the end of a line is a soft
/// line break. Hex digits are uppercase or lowercase.
pub fn decode_quoted_printable(input: &[u8]) -> Result<Vec<u8>, MimeError> {
    let mut out = Vec::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        if input[i] != b'=' {
            out.push(input[i]);
            i += 1;
            continue;
        }
        if i + 1 >= input.len() {
            return Err(MimeError::InvalidQuotedPrintable);
        }
        if input[i + 1] == b'\n' {
            i += 2;
            continue;
        }
        if input[i + 1] == b'\r' {
            if i + 2 < input.len() && input[i + 2] == b'\n' {
                i += 3;
                continue;
            }
            return Err(MimeError::InvalidQuotedPrintable);
        }
        if i + 2 >= input.len() {
            return Err(MimeError::InvalidQuotedPrintable);
        }
        let high = hex_value(input[i + 1]).ok_or(MimeError::InvalidQuotedPrintable)?;
        let low = hex_value(input[i + 2]).ok_or(MimeError::InvalidQuotedPrintable)?;
        out.push((high << 4) | low);
        i += 3;
    }
    Ok(out)
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Decode body bytes with a Content-Transfer-Encoding value.
pub fn decode_transfer(body: &[u8], encoding: &str) -> Result<Vec<u8>, MimeError> {
    let encoding = encoding.trim().to_ascii_lowercase();
    match encoding.as_str() {
        "base64" => decode_base64(body),
        "quoted-printable" => decode_quoted_printable(body),
        "7bit" | "8bit" | "binary" | "" => Ok(body.to_vec()),
        other => Err(MimeError::InvalidTransferEncoding(other.to_string())),
    }
}

/// Convert bytes in `charset` to UTF-8 text. Bad byte sequences become the
/// replacement character.
pub fn decode_charset(bytes: &[u8], charset: &str) -> Result<String, MimeError> {
    let label = charset.trim().trim_matches('"');
    let encoding = Encoding::for_label(label.as_bytes())
        .ok_or_else(|| MimeError::UnsupportedCharset(label.to_string()))?;
    let (text, _, _) = encoding.decode(bytes);
    Ok(text.into_owned())
}

fn header_param(value: &str, name: &str) -> Option<String> {
    for part in value.split(';').skip(1) {
        let Some((key, raw)) = part.split_once('=') else {
            continue;
        };
        if key.trim().eq_ignore_ascii_case(name) {
            let trimmed = raw.trim();
            let unquoted =
                if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
                    &trimmed[1..trimmed.len() - 1]
                } else {
                    trimmed
                };
            return Some(unquoted.to_string());
        }
    }
    None
}

/// The boundary from a Content-Type value, when present.
pub fn boundary_from_content_type(content_type: &str) -> Option<String> {
    header_param(content_type, "boundary")
}

fn charset_from_content_type(content_type: &str) -> Option<String> {
    header_param(content_type, "charset")
}

/// Decode a text part to UTF-8 using its transfer encoding and charset.
pub fn decode_text(headers: &Headers, body: &[u8]) -> Result<String, MimeError> {
    let transfer = headers.get("Content-Transfer-Encoding").unwrap_or("7bit");
    let bytes = decode_transfer(body, transfer)?;
    let content_type = headers.get("Content-Type").unwrap_or("text/plain");
    let charset = charset_from_content_type(content_type).unwrap_or_else(|| "utf-8".to_string());
    decode_charset(&bytes, &charset)
}

/// One MIME part: its headers and raw body bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MimePart {
    pub headers: Headers,
    pub body: Vec<u8>,
}

impl MimePart {
    /// Parse one part from raw bytes. Headers end at the first empty line.
    pub fn parse(raw: &[u8]) -> Result<Self, MimeError> {
        let (header_bytes, body) = split_part(raw)?;
        let text =
            std::str::from_utf8(header_bytes).map_err(|_| MimeError::InvalidHeaderEncoding)?;
        let headers = Headers::parse(text)?;
        Ok(MimePart {
            headers,
            body: body.to_vec(),
        })
    }
}

fn split_part(raw: &[u8]) -> Result<(&[u8], &[u8]), MimeError> {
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
    Err(MimeError::MissingSeparator)
}

/// Split a multipart body by its boundary and parse each part.
pub fn parse_multipart(content_type: &str, body: &[u8]) -> Result<Vec<MimePart>, MimeError> {
    let boundary = boundary_from_content_type(content_type).ok_or(MimeError::MissingBoundary)?;
    if boundary.is_empty() {
        return Err(MimeError::MissingBoundary);
    }
    let delimiter = format!("--{boundary}");
    let closing = format!("--{boundary}--");
    let delimiter = delimiter.as_bytes();
    let closing = closing.as_bytes();

    let mut raw_parts: Vec<&[u8]> = Vec::new();
    let mut start: Option<usize> = None;
    let mut closed = false;
    let mut pos = 0;
    while pos < body.len() {
        let line_start = pos;
        let (line_end, next) = match body[pos..].iter().position(|&b| b == b'\n') {
            Some(rel) => {
                let nl = pos + rel;
                (nl, nl + 1)
            }
            None => (body.len(), body.len()),
        };
        let mut line = &body[line_start..line_end];
        if line.ends_with(b"\r") {
            line = &line[..line.len() - 1];
        }
        if line == closing {
            if let Some(part_start) = start.take() {
                raw_parts.push(trim_part_tail(&body[part_start..line_start]));
            }
            closed = true;
            break;
        }
        if line == delimiter {
            if let Some(part_start) = start.take() {
                raw_parts.push(trim_part_tail(&body[part_start..line_start]));
            }
            start = Some(next);
        }
        pos = next;
    }

    if !closed {
        return Err(MimeError::MissingBoundary);
    }

    let mut parts = Vec::with_capacity(raw_parts.len());
    for raw in raw_parts {
        parts.push(MimePart::parse(raw)?);
    }
    Ok(parts)
}

fn trim_part_tail(raw: &[u8]) -> &[u8] {
    if raw.ends_with(b"\r\n") {
        &raw[..raw.len() - 2]
    } else if raw.ends_with(b"\n") {
        &raw[..raw.len() - 1]
    } else {
        raw
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_decodes_known_text_and_ignores_whitespace() {
        assert_eq!(decode_base64(b"aGVsbG8gd29ybGQ=").unwrap(), b"hello world");
        assert_eq!(
            decode_base64(b"aGVs\r\nbG8g\nd29ybGQ=").unwrap(),
            b"hello world"
        );
        assert_eq!(decode_base64(b"").unwrap(), b"");
        assert_eq!(decode_base64(b"aGVsbG8").unwrap(), b"hello");
        assert!(decode_base64(b"!!!").is_err());
        assert!(decode_base64(b"a").is_err());
    }

    #[test]
    fn quoted_printable_decodes_hex_and_soft_breaks() {
        assert_eq!(
            decode_quoted_printable(b"hello=20world").unwrap(),
            b"hello world"
        );
        assert_eq!(
            decode_quoted_printable(b"foo=\r\nbar=\nbaz").unwrap(),
            b"foobarbaz"
        );
        assert_eq!(decode_quoted_printable(b"caf=e9").unwrap(), b"caf\xe9");
        assert_eq!(
            decode_quoted_printable(b"caf=C3=A9").unwrap(),
            "café".as_bytes()
        );
        assert_eq!(decode_quoted_printable(b"").unwrap(), b"");
        assert_eq!(
            decode_quoted_printable(b"bad=ZZ"),
            Err(MimeError::InvalidQuotedPrintable)
        );
        assert_eq!(
            decode_quoted_printable(b"trailing="),
            Err(MimeError::InvalidQuotedPrintable)
        );
        assert_eq!(
            decode_quoted_printable(b"bad=\rX"),
            Err(MimeError::InvalidQuotedPrintable)
        );
    }

    #[test]
    fn charsets_convert_to_utf8() {
        assert_eq!(
            decode_charset("héllo".as_bytes(), "utf-8").unwrap(),
            "héllo"
        );
        assert_eq!(decode_charset(&[0xE9], "iso-8859-1").unwrap(), "é");
        assert_eq!(decode_charset(&[0x80], "windows-1252").unwrap(), "\u{20ac}");
        assert_eq!(
            decode_charset(&[0xff, 0xff], "utf-8").unwrap(),
            "\u{fffd}\u{fffd}"
        );
        assert_eq!(
            decode_charset(b"x", "not-a-charset"),
            Err(MimeError::UnsupportedCharset("not-a-charset".to_string()))
        );
    }

    #[test]
    fn transfer_and_text_decode() {
        assert_eq!(decode_transfer(b"raw", "7bit").unwrap(), b"raw");
        assert_eq!(decode_transfer(b"raw", "8bit").unwrap(), b"raw");
        assert_eq!(decode_transfer(b"raw", "binary").unwrap(), b"raw");
        assert_eq!(
            decode_transfer(b"raw", "rot13"),
            Err(MimeError::InvalidTransferEncoding("rot13".to_string()))
        );

        let headers = Headers::parse(
            "Content-Type: text/plain; charset=\"iso-8859-1\"\nContent-Transfer-Encoding: quoted-printable\n",
        )
        .unwrap();
        assert_eq!(decode_text(&headers, b"caf=E9").unwrap(), "café");

        let headers = Headers::parse("Content-Type: text/plain\n").unwrap();
        assert_eq!(decode_text(&headers, b"plain").unwrap(), "plain");
    }

    #[test]
    fn multipart_splits_parts_and_preserves_headers() {
        let content_type = "multipart/mixed; boundary=\"abc123\"";
        assert_eq!(
            boundary_from_content_type(content_type).as_deref(),
            Some("abc123")
        );
        assert_eq!(boundary_from_content_type("text/plain").as_deref(), None);

        let body = b"preamble\r\n--abc123\r\nContent-Type: text/plain; charset=utf-8\r\nSubject: one\r\n\r\nHello\r\n--abc123\r\nContent-Type: text/html\r\nContent-Transfer-Encoding: base64\r\n\r\nPGI+aGk8L2I+\r\n--abc123--\r\nepilogue";
        let parts = parse_multipart(content_type, body).unwrap();
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].headers.get("Subject"), Some("one"));
        assert_eq!(parts[0].body, b"Hello");
        assert_eq!(
            decode_text(&parts[0].headers, &parts[0].body).unwrap(),
            "Hello"
        );

        assert_eq!(parts[1].headers.get("Content-Type"), Some("text/html"));
        assert_eq!(
            decode_transfer(&parts[1].body, "base64").unwrap(),
            b"<b>hi</b>"
        );
    }

    #[test]
    fn multipart_errors() {
        assert_eq!(
            parse_multipart("text/plain", b"body"),
            Err(MimeError::MissingBoundary)
        );
        assert_eq!(
            parse_multipart("multipart/mixed; boundary=x", b"--x\r\nA: b\r\n\r\nbody"),
            Err(MimeError::MissingBoundary)
        );
        assert_eq!(
            parse_multipart(
                "multipart/mixed; boundary=x",
                b"--x\r\nNo colon here\r\n\r\nbody\r\n--x--\r\n"
            ),
            Err(MimeError::Header(HeaderError::MissingColon))
        );
        assert_eq!(
            MimePart::parse(b"no separator"),
            Err(MimeError::MissingSeparator)
        );
        assert_eq!(
            MimePart::parse(b"A: \xff\r\n\r\nbody"),
            Err(MimeError::InvalidHeaderEncoding)
        );
    }
}
