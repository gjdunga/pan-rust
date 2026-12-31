//! Binary post decode: yEnc and uuencode.

use std::fmt;

/// The error for binary post decode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BinaryError {
    InvalidYenc(String),
    CrcMismatch { expected: u32, actual: u32 },
    SizeMismatch { expected: u64, actual: usize },
    InconsistentParts(String),
    InvalidUuencode(String),
}

impl fmt::Display for BinaryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BinaryError::InvalidYenc(text) => write!(f, "invalid yEnc data: {text}"),
            BinaryError::CrcMismatch { expected, actual } => {
                write!(
                    f,
                    "yEnc CRC mismatch: expected {expected:08x}, got {actual:08x}"
                )
            }
            BinaryError::SizeMismatch { expected, actual } => {
                write!(f, "size mismatch: expected {expected}, got {actual}")
            }
            BinaryError::InconsistentParts(text) => {
                write!(f, "inconsistent yEnc parts: {text}")
            }
            BinaryError::InvalidUuencode(text) => write!(f, "invalid uuencode data: {text}"),
        }
    }
}

impl std::error::Error for BinaryError {}

/// One decoded yEnc article or part.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct YencPart {
    pub name: String,
    pub total_size: Option<u64>,
    pub part: Option<u32>,
    pub total: Option<u32>,
    pub begin: Option<u64>,
    pub end: Option<u64>,
    pub data: Vec<u8>,
}

fn parse_pairs(rest: &str) -> Vec<(String, String)> {
    let bytes = rest.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i] == b' ' {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let key_start = i;
        while i < bytes.len() && bytes[i] != b'=' && bytes[i] != b' ' {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            while i < bytes.len() && bytes[i] != b' ' {
                i += 1;
            }
            continue;
        }
        let key = &rest[key_start..i];
        i += 1;
        let value_start = i;
        if key.eq_ignore_ascii_case("name") {
            out.push((key.to_string(), rest[value_start..].trim_end().to_string()));
            break;
        }
        while i < bytes.len() && bytes[i] != b' ' {
            i += 1;
        }
        out.push((key.to_string(), rest[value_start..i].to_string()));
    }
    out
}

fn pairs_value<'a>(pairs: &'a [(String, String)], key: &str) -> Option<&'a str> {
    pairs
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(key))
        .map(|(_, value)| value.as_str())
}

fn parse_u64(value: &str, field: &str) -> Result<u64, BinaryError> {
    value
        .trim()
        .parse::<u64>()
        .map_err(|_| BinaryError::InvalidYenc(format!("bad {field}: {value}")))
}

fn parse_u32(value: &str, field: &str) -> Result<u32, BinaryError> {
    value
        .trim()
        .parse::<u32>()
        .map_err(|_| BinaryError::InvalidYenc(format!("bad {field}: {value}")))
}

fn parse_crc(value: &str) -> Result<u32, BinaryError> {
    u32::from_str_radix(value.trim(), 16)
        .map_err(|_| BinaryError::InvalidYenc(format!("bad crc32: {value}")))
}

fn decode_yenc_line(line: &[u8]) -> Result<Vec<u8>, BinaryError> {
    let mut out = Vec::with_capacity(line.len());
    let mut i = 0;
    while i < line.len() {
        let byte = line[i];
        if byte == b'=' {
            if i + 1 >= line.len() {
                return Err(BinaryError::InvalidYenc(
                    "escape at end of line".to_string(),
                ));
            }
            let escaped = line[i + 1].wrapping_sub(64);
            out.push(escaped.wrapping_sub(42));
            i += 2;
        } else {
            out.push(byte.wrapping_sub(42));
            i += 1;
        }
    }
    Ok(out)
}

/// Decode one yEnc article or part from its raw body.
pub fn decode_yenc_part(input: &[u8]) -> Result<YencPart, BinaryError> {
    let mut lines = input.split(|&b| b == b'\n').map(|line| {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        line
    });

    let mut begin: Option<Vec<(String, String)>> = None;
    for line in lines.by_ref() {
        if let Some(rest) = line.strip_prefix(b"=ybegin ") {
            let text = std::str::from_utf8(rest)
                .map_err(|_| BinaryError::InvalidYenc("=ybegin is not text".to_string()))?;
            begin = Some(parse_pairs(text));
            break;
        }
    }
    let Some(begin) = begin else {
        return Err(BinaryError::InvalidYenc("missing =ybegin".to_string()));
    };

    let name = pairs_value(&begin, "name")
        .filter(|name| !name.is_empty())
        .ok_or_else(|| BinaryError::InvalidYenc("missing name".to_string()))?
        .to_string();
    let size_text = pairs_value(&begin, "size")
        .ok_or_else(|| BinaryError::InvalidYenc("missing size".to_string()))?;
    let total_size = parse_u64(size_text, "size")?;

    let part = match pairs_value(&begin, "part") {
        Some(value) => Some(parse_u32(value, "part")?),
        None => None,
    };
    let total = match pairs_value(&begin, "total") {
        Some(value) => Some(parse_u32(value, "total")?),
        None => None,
    };
    if part.is_some() != total.is_some() {
        return Err(BinaryError::InvalidYenc(
            "part and total must appear together".to_string(),
        ));
    }
    if let (Some(part), Some(total)) = (part, total) {
        if part == 0 || total == 0 || part > total {
            return Err(BinaryError::InvalidYenc(format!("bad part {part}/{total}")));
        }
    }

    let mut data = Vec::new();
    let mut begin_offset = None;
    let mut end_offset = None;
    let mut end_line: Option<&[u8]> = None;

    for line in lines.by_ref() {
        if let Some(rest) = line.strip_prefix(b"=ypart ") {
            let text = std::str::from_utf8(rest)
                .map_err(|_| BinaryError::InvalidYenc("=ypart is not text".to_string()))?;
            let pairs = parse_pairs(text);
            let begin_value = pairs_value(&pairs, "begin")
                .ok_or_else(|| BinaryError::InvalidYenc("missing begin".to_string()))?;
            let end_value = pairs_value(&pairs, "end")
                .ok_or_else(|| BinaryError::InvalidYenc("missing end".to_string()))?;
            let b = parse_u64(begin_value, "begin")?;
            let e = parse_u64(end_value, "end")?;
            if b == 0 || e < b {
                return Err(BinaryError::InvalidYenc(format!(
                    "bad ypart range {b}..={e}"
                )));
            }
            begin_offset = Some(b);
            end_offset = Some(e);
            continue;
        }
        if let Some(rest) = line.strip_prefix(b"=yend") {
            end_line = Some(rest);
            break;
        }
        data.extend(decode_yenc_line(line)?);
    }

    let Some(end_rest) = end_line else {
        return Err(BinaryError::InvalidYenc("missing =yend".to_string()));
    };
    let end_text = std::str::from_utf8(end_rest)
        .map_err(|_| BinaryError::InvalidYenc("=yend is not text".to_string()))?;
    let end_pairs = parse_pairs(end_text.trim_start());

    if let Some(end_size) = pairs_value(&end_pairs, "size") {
        let end_size = parse_u64(end_size, "end size")?;
        if end_size != data.len() as u64 {
            return Err(BinaryError::SizeMismatch {
                expected: end_size,
                actual: data.len(),
            });
        }
    }
    if let Some(part_value) = pairs_value(&end_pairs, "part") {
        let end_part = parse_u32(part_value, "end part")?;
        if part != Some(end_part) {
            return Err(BinaryError::InvalidYenc("part mismatch".to_string()));
        }
    }
    if let Some(total_value) = pairs_value(&end_pairs, "total") {
        let end_total = parse_u32(total_value, "end total")?;
        if total != Some(end_total) {
            return Err(BinaryError::InvalidYenc("total mismatch".to_string()));
        }
    }

    let expected_crc =
        pairs_value(&end_pairs, "pcrc32").or_else(|| pairs_value(&end_pairs, "crc32"));
    if let Some(crc_text) = expected_crc {
        let expected = parse_crc(crc_text)?;
        let actual = crc32fast::hash(&data);
        if expected != actual {
            return Err(BinaryError::CrcMismatch { expected, actual });
        }
    }

    if let (Some(begin_offset), Some(end_offset)) = (begin_offset, end_offset) {
        let expected_len = end_offset
            .checked_sub(begin_offset)
            .and_then(|d| d.checked_add(1))
            .ok_or_else(|| BinaryError::InvalidYenc("ypart range overflow".to_string()))?;
        if expected_len != data.len() as u64 {
            return Err(BinaryError::SizeMismatch {
                expected: expected_len,
                actual: data.len(),
            });
        }
    }

    Ok(YencPart {
        name,
        total_size: Some(total_size),
        part,
        total,
        begin: begin_offset,
        end: end_offset,
        data,
    })
}

/// Assemble decoded yEnc parts into the whole file. Parts must form the full
/// set `1..=total`, in order, with the same name and size.
pub fn assemble_yenc_parts(parts: Vec<YencPart>) -> Result<Vec<u8>, BinaryError> {
    if parts.is_empty() {
        return Err(BinaryError::InconsistentParts("no yEnc parts".to_string()));
    }
    if parts.len() == 1 && parts[0].part.is_none() {
        let part = &parts[0];
        let size = part.total_size.unwrap_or(part.data.len() as u64);
        if size != part.data.len() as u64 {
            return Err(BinaryError::SizeMismatch {
                expected: size,
                actual: part.data.len(),
            });
        }
        return Ok(part.data.clone());
    }

    let name = parts[0].name.clone();
    let total = parts[0]
        .total
        .ok_or_else(|| BinaryError::InconsistentParts("missing total part count".to_string()))?;
    let total_size = parts[0].total_size;
    for part in &parts {
        if part.name != name {
            return Err(BinaryError::InconsistentParts(format!(
                "name mismatch: '{}' vs '{}'",
                name, part.name
            )));
        }
        if part.total != Some(total) {
            return Err(BinaryError::InconsistentParts(
                "total part count mismatch".to_string(),
            ));
        }
        if part.total_size != total_size {
            return Err(BinaryError::InconsistentParts(
                "total size mismatch".to_string(),
            ));
        }
    }
    if parts.len() as u32 != total {
        return Err(BinaryError::InconsistentParts(format!(
            "expected {total} parts, found {}",
            parts.len()
        )));
    }

    let mut parts = parts;
    parts.sort_by_key(|part| part.part);
    let mut expected_offset: u64 = 0;
    let mut out = Vec::new();
    for (index, part) in parts.iter().enumerate() {
        let expected_part = index as u32 + 1;
        if part.part != Some(expected_part) {
            return Err(BinaryError::InconsistentParts(format!(
                "missing part {expected_part}"
            )));
        }
        if let (Some(begin), Some(end)) = (part.begin, part.end) {
            if begin != expected_offset + 1 {
                return Err(BinaryError::InconsistentParts(format!(
                    "part {expected_part} starts at {begin}, expected {}",
                    expected_offset + 1
                )));
            }
            if end != begin + part.data.len() as u64 - 1 {
                return Err(BinaryError::InconsistentParts(format!(
                    "part {expected_part} range does not match data length"
                )));
            }
            expected_offset = end;
        } else {
            expected_offset += part.data.len() as u64;
        }
        out.extend_from_slice(&part.data);
    }
    if let Some(size) = total_size {
        if size != out.len() as u64 {
            return Err(BinaryError::SizeMismatch {
                expected: size,
                actual: out.len(),
            });
        }
    }
    Ok(out)
}

/// One decoded uuencode file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UuFile {
    pub name: String,
    pub mode: u32,
    pub data: Vec<u8>,
}

fn uu_value(byte: u8) -> Result<u8, BinaryError> {
    if !(32..=96).contains(&byte) {
        return Err(BinaryError::InvalidUuencode(format!(
            "bad character byte {byte}"
        )));
    }
    Ok((byte - 32) & 0x3f)
}

/// Decode one uuencoded file.
pub fn decode_uuencode(input: &[u8]) -> Result<UuFile, BinaryError> {
    let mut lines = input.split(|&b| b == b'\n').map(|line| {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        line
    });

    let mut begin: Option<(u32, String)> = None;
    for line in lines.by_ref() {
        if let Some(rest) = line.strip_prefix(b"begin ") {
            let text = std::str::from_utf8(rest)
                .map_err(|_| BinaryError::InvalidUuencode("begin line is not text".to_string()))?;
            let mut parts = text.splitn(2, ' ');
            let mode_text = parts
                .next()
                .ok_or_else(|| BinaryError::InvalidUuencode("missing mode".to_string()))?;
            let name = parts
                .next()
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .ok_or_else(|| BinaryError::InvalidUuencode("missing name".to_string()))?;
            let mode = u32::from_str_radix(mode_text.trim(), 8)
                .map_err(|_| BinaryError::InvalidUuencode("bad mode".to_string()))?;
            begin = Some((mode, name.to_string()));
            break;
        }
    }
    let Some((mode, name)) = begin else {
        return Err(BinaryError::InvalidUuencode("missing begin".to_string()));
    };

    let mut data = Vec::new();
    let mut saw_end = false;
    for line in lines {
        if line == b"end" {
            saw_end = true;
            break;
        }
        if line.is_empty() {
            continue;
        }
        let length = uu_value(line[0])? as usize;
        if length == 0 {
            continue;
        }
        let needed_chars = length.div_ceil(3) * 4;
        if line.len() < 1 + needed_chars {
            return Err(BinaryError::InvalidUuencode(
                "short uuencode line".to_string(),
            ));
        }
        let mut line_out = Vec::with_capacity(length);
        for group in line[1..1 + needed_chars].chunks_exact(4) {
            let a = uu_value(group[0])?;
            let b = uu_value(group[1])?;
            let c = uu_value(group[2])?;
            let d = uu_value(group[3])?;
            line_out.push((a << 2) | (b >> 4));
            line_out.push((b << 4) | (c >> 2));
            line_out.push((c << 6) | d);
        }
        line_out.truncate(length);
        data.extend_from_slice(&line_out);
    }
    if !saw_end {
        return Err(BinaryError::InvalidUuencode("missing end".to_string()));
    }
    Ok(UuFile { name, mode, data })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yenc_decodes_known_bytes_and_checks_crc() {
        let input = b"=ybegin line=128 size=9 name=test.txt\r\n[\\]^_`abc\r\n=yend size=9 crc32=cbf43926\r\n";
        let part = decode_yenc_part(input).unwrap();
        assert_eq!(part.name, "test.txt");
        assert_eq!(part.total_size, Some(9));
        assert_eq!(part.part, None);
        assert_eq!(part.data, b"123456789");
    }

    #[test]
    fn yenc_handles_escapes() {
        let input = b"=ybegin size=4 name=esc.bin\r\n=J=M=}=@\r\n=yend size=4\r\n";
        let part = decode_yenc_part(input).unwrap();
        assert_eq!(part.data, [224, 227, 19, 214]);
    }

    #[test]
    fn yenc_crc_mismatch_is_an_error() {
        let input =
            b"=ybegin size=9 name=test.txt\r\n[\\]^_`abc\r\n=yend size=9 crc32=00000000\r\n";
        assert_eq!(
            decode_yenc_part(input),
            Err(BinaryError::CrcMismatch {
                expected: 0,
                actual: 0xcbf43926
            })
        );
    }

    #[test]
    fn yenc_size_and_header_errors() {
        assert!(matches!(
            decode_yenc_part(b"not yenc"),
            Err(BinaryError::InvalidYenc(_))
        ));
        assert!(matches!(
            decode_yenc_part(b"=ybegin size=1 name=a\r\nA\r\n"),
            Err(BinaryError::InvalidYenc(_))
        ));
        assert_eq!(
            decode_yenc_part(b"=ybegin size=9 name=a\r\n[\\]^_`abc\r\n=yend size=8\r\n"),
            Err(BinaryError::SizeMismatch {
                expected: 8,
                actual: 9
            })
        );
        assert!(matches!(
            decode_yenc_part(b"=ybegin size=1\r\nA\r\n=yend size=1\r\n"),
            Err(BinaryError::InvalidYenc(_))
        ));
        assert!(matches!(
            decode_yenc_part(b"=ybegin size=1 name=a\r\n=\r\n=yend size=1\r\n"),
            Err(BinaryError::InvalidYenc(_))
        ));
    }

    #[test]
    fn yenc_multipart_assembles_in_order() {
        let part1 = decode_yenc_part(
            b"=ybegin part=1 total=2 line=128 size=4 name=file.bin\r\n=ypart begin=1 end=2\r\n[\\\r\n=yend size=2 part=1 total=2 pcrc32=4f5344cd\r\n",
        )
        .unwrap();
        let part2 = decode_yenc_part(
            b"=ybegin part=2 total=2 line=128 size=4 name=file.bin\r\n=ypart begin=3 end=4\r\n]^\r\n=yend size=2 part=2 total=2 pcrc32=9406837a\r\n",
        )
        .unwrap();
        assert_eq!(part1.data, b"12");
        assert_eq!(part2.data, b"34");
        let assembled = assemble_yenc_parts(vec![part2, part1]).unwrap();
        assert_eq!(assembled, b"1234");
    }

    #[test]
    fn yenc_multipart_errors() {
        let part1 = decode_yenc_part(
            b"=ybegin part=1 total=2 line=128 size=4 name=file.bin\r\n=ypart begin=1 end=2\r\n[\\\r\n=yend size=2 part=1 total=2\r\n",
        )
        .unwrap();
        let part2 = decode_yenc_part(
            b"=ybegin part=2 total=2 line=128 size=4 name=file.bin\r\n=ypart begin=3 end=4\r\n]^\r\n=yend size=2 part=2 total=2\r\n",
        )
        .unwrap();

        assert!(matches!(
            assemble_yenc_parts(vec![]),
            Err(BinaryError::InconsistentParts(_))
        ));
        assert!(matches!(
            assemble_yenc_parts(vec![part1.clone()]),
            Err(BinaryError::InconsistentParts(_))
        ));
        let mut wrong_name = part2.clone();
        wrong_name.name = "other.bin".to_string();
        assert!(matches!(
            assemble_yenc_parts(vec![part1.clone(), wrong_name]),
            Err(BinaryError::InconsistentParts(_))
        ));
        let mut wrong_size = part2;
        wrong_size.total_size = Some(99);
        assert!(matches!(
            assemble_yenc_parts(vec![part1, wrong_size]),
            Err(BinaryError::InconsistentParts(_))
        ));
    }

    #[test]
    fn uuencode_decodes_file() {
        let input = b"begin 644 test.txt\r\n%:&5L;&\\`\r\n`\r\nend\r\n";
        let file = decode_uuencode(input).unwrap();
        assert_eq!(file.name, "test.txt");
        assert_eq!(file.mode, 0o644);
        assert_eq!(file.data, b"hello");
    }

    #[test]
    fn uuencode_errors() {
        assert!(matches!(
            decode_uuencode(b"hello"),
            Err(BinaryError::InvalidUuencode(_))
        ));
        assert!(matches!(
            decode_uuencode(b"begin 644 x\r\n%:&5L;&\\`\r\n"),
            Err(BinaryError::InvalidUuencode(_))
        ));
        assert!(matches!(
            decode_uuencode(b"begin 644 x\r\n%:&5\r\nend\r\n"),
            Err(BinaryError::InvalidUuencode(_))
        ));
        assert!(matches!(
            decode_uuencode(b"begin 999 x\r\nend\r\n"),
            Err(BinaryError::InvalidUuencode(_))
        ));
    }
}
