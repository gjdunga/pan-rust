//! NZB parsing and the export interface with stubs (ADR 0010, issue #2).

use std::fmt;

use crate::message_id::MessageId;
use crate::newsgroup::NewsgroupName;

/// One segment of an NZB file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NzbSegment {
    pub bytes: u64,
    pub number: u32,
    pub message_id: MessageId,
}

/// One file entry in an NZB.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NzbFile {
    pub subject: String,
    pub poster: String,
    pub date: i64,
    pub groups: Vec<NewsgroupName>,
    pub segments: Vec<NzbSegment>,
}

/// A parsed NZB document.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Nzb {
    pub files: Vec<NzbFile>,
}

impl Nzb {
    /// Parse an NZB XML document. Segment lists are sorted by number.
    pub fn parse(xml: &str) -> Result<Self, NzbError> {
        let document =
            roxmltree::Document::parse(xml).map_err(|err| NzbError::Xml(err.to_string()))?;
        let root = document.root_element();
        if root.tag_name().name() != "nzb" {
            return Err(NzbError::MissingRoot);
        }

        let mut files = Vec::new();
        for files_node in root
            .children()
            .filter(|node| node.is_element() && node.tag_name().name() == "files")
        {
            for file_node in files_node
                .children()
                .filter(|node| node.is_element() && node.tag_name().name() == "file")
            {
                files.push(parse_file(file_node)?);
            }
        }
        Ok(Nzb { files })
    }

    /// All Message-IDs in file and segment order.
    pub fn message_ids(&self) -> Vec<&MessageId> {
        self.files
            .iter()
            .flat_map(|file| file.segments.iter().map(|segment| &segment.message_id))
            .collect()
    }
}

fn parse_file(node: roxmltree::Node<'_, '_>) -> Result<NzbFile, NzbError> {
    let subject = node.attribute("subject").unwrap_or("").to_string();
    let poster = node.attribute("poster").unwrap_or("").to_string();
    let date = match node.attribute("date") {
        Some(value) => value
            .trim()
            .parse::<i64>()
            .map_err(|_| NzbError::InvalidAttribute(format!("bad file date '{value}'")))?,
        None => 0,
    };

    let mut groups = Vec::new();
    for group_node in node
        .children()
        .filter(|child| child.is_element() && child.tag_name().name() == "groups")
    {
        for group in group_node
            .children()
            .filter(|child| child.is_element() && child.tag_name().name() == "group")
        {
            let text = group.text().unwrap_or("").trim();
            let name = text
                .parse::<NewsgroupName>()
                .map_err(|err| NzbError::InvalidGroup(format!("'{text}': {err}")))?;
            groups.push(name);
        }
    }

    let mut segments = Vec::new();
    for segments_node in node
        .children()
        .filter(|child| child.is_element() && child.tag_name().name() == "segments")
    {
        for segment_node in segments_node
            .children()
            .filter(|child| child.is_element() && child.tag_name().name() == "segment")
        {
            let bytes_text = segment_node
                .attribute("bytes")
                .ok_or_else(|| NzbError::InvalidSegment("segment has no bytes".to_string()))?;
            let bytes = bytes_text
                .trim()
                .parse::<u64>()
                .map_err(|_| NzbError::InvalidSegment(format!("bad bytes '{bytes_text}'")))?;
            let number_text = segment_node
                .attribute("number")
                .ok_or_else(|| NzbError::InvalidSegment("segment has no number".to_string()))?;
            let number = number_text
                .trim()
                .parse::<u32>()
                .map_err(|_| NzbError::InvalidSegment(format!("bad number '{number_text}'")))?;
            if number == 0 {
                return Err(NzbError::InvalidSegment(
                    "segment number must be at least 1".to_string(),
                ));
            }
            let text = segment_node.text().unwrap_or("").trim();
            let message_id = text
                .parse::<MessageId>()
                .map_err(|err| NzbError::InvalidMessageId(format!("'{text}': {err}")))?;
            segments.push(NzbSegment {
                bytes,
                number,
                message_id,
            });
        }
    }
    segments.sort_by_key(|segment| segment.number);
    for pair in segments.windows(2) {
        if pair[0].number == pair[1].number {
            return Err(NzbError::InvalidSegment(format!(
                "duplicate segment number {}",
                pair[0].number
            )));
        }
    }

    Ok(NzbFile {
        subject,
        poster,
        date,
        groups,
        segments,
    })
}

/// The error for NZB parsing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NzbError {
    Xml(String),
    MissingRoot,
    InvalidAttribute(String),
    InvalidGroup(String),
    InvalidSegment(String),
    InvalidMessageId(String),
}

impl fmt::Display for NzbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NzbError::Xml(text) => write!(f, "invalid NZB XML: {text}"),
            NzbError::MissingRoot => f.write_str("NZB root element must be <nzb>"),
            NzbError::InvalidAttribute(text) => write!(f, "invalid NZB attribute: {text}"),
            NzbError::InvalidGroup(text) => write!(f, "invalid NZB Newsgroup: {text}"),
            NzbError::InvalidSegment(text) => write!(f, "invalid NZB segment: {text}"),
            NzbError::InvalidMessageId(text) => write!(f, "invalid NZB Message-ID: {text}"),
        }
    }
}

impl std::error::Error for NzbError {}

/// External program target for NZB export.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportTarget {
    Sabnzbd,
    NzbGet,
}

impl fmt::Display for ExportTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ExportTarget::Sabnzbd => "SABnzbd",
            ExportTarget::NzbGet => "NZBGet",
        })
    }
}

/// The error for NZB export.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportError {
    NotSupportedYet(ExportTarget),
}

impl fmt::Display for ExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ExportError::NotSupportedYet(target) => {
                write!(f, "NZB export to {target} is not supported yet")
            }
        }
    }
}

impl std::error::Error for ExportError {}

/// Export an NZB to an external program. The first release ships only the
/// stub adapter; issue #2 tracks the real adapters.
pub trait NzbExport {
    fn export(&self, target: ExportTarget, nzb: &Nzb) -> Result<(), ExportError>;
}

/// Stub export adapter for SABnzbd and NZBGet.
#[derive(Clone, Copy, Debug, Default)]
pub struct StubNzbExport;

impl NzbExport for StubNzbExport {
    fn export(&self, target: ExportTarget, _nzb: &Nzb) -> Result<(), ExportError> {
        Err(ExportError::NotSupportedYet(target))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<nzb xmlns="http://www.newzbin.com/DTD/2003/nzb">
  <head><meta type="title">sample</meta></head>
  <files>
    <file poster="Alice &lt;alice@example.org&gt;" date="1700000000" subject="sample [1/2] - file.rar">
      <groups><group>alt.binaries.test</group><group>alt.foo</group></groups>
      <segments>
        <segment bytes="500" number="2">&lt;seg2@example.org&gt;</segment>
        <segment bytes="400" number="1">&lt;seg1@example.org&gt;</segment>
      </segments>
    </file>
    <file poster="Bob" date="1700000001" subject="sample [2/2]">
      <groups><group>alt.binaries.test</group></groups>
      <segments>
        <segment bytes="300" number="1">&lt;seg3@example.org&gt;</segment>
      </segments>
    </file>
  </files>
</nzb>"#;

    #[test]
    fn parses_sample_nzb() {
        let nzb = Nzb::parse(SAMPLE).unwrap();
        assert_eq!(nzb.files.len(), 2);
        let first = &nzb.files[0];
        assert_eq!(first.poster, "Alice <alice@example.org>");
        assert_eq!(first.date, 1700000000);
        assert_eq!(first.subject, "sample [1/2] - file.rar");
        assert_eq!(
            first.groups,
            vec![
                "alt.binaries.test".parse::<NewsgroupName>().unwrap(),
                "alt.foo".parse::<NewsgroupName>().unwrap()
            ]
        );
        assert_eq!(first.segments.len(), 2);
        assert_eq!(first.segments[0].number, 1);
        assert_eq!(first.segments[0].bytes, 400);
        assert_eq!(first.segments[0].message_id.as_str(), "<seg1@example.org>");
        assert_eq!(first.segments[1].message_id.as_str(), "<seg2@example.org>");
        assert_eq!(
            nzb.message_ids()
                .iter()
                .map(|id| id.as_str())
                .collect::<Vec<_>>(),
            vec![
                "<seg1@example.org>",
                "<seg2@example.org>",
                "<seg3@example.org>"
            ]
        );
    }

    #[test]
    fn parses_empty_nzb() {
        let nzb = Nzb::parse("<nzb><files/></nzb>").unwrap();
        assert!(nzb.files.is_empty());
        assert!(nzb.message_ids().is_empty());
    }

    #[test]
    fn rejects_bad_nzb() {
        assert!(matches!(
            Nzb::parse("<notnzb/>"),
            Err(NzbError::MissingRoot)
        ));
        assert!(matches!(Nzb::parse("<nzb>"), Err(NzbError::Xml(_))));
        assert!(matches!(
            Nzb::parse(
                "<nzb><files><file><groups><group>bad group</group></groups></file></files></nzb>"
            ),
            Err(NzbError::InvalidGroup(_))
        ));
        assert!(matches!(
            Nzb::parse(
                "<nzb><files><file><segments><segment bytes=\"1\" number=\"1\">not-an-id</segment></segments></file></files></nzb>"
            ),
            Err(NzbError::InvalidMessageId(_))
        ));
        assert!(matches!(
            Nzb::parse(
                "<nzb><files><file><segments><segment bytes=\"x\" number=\"1\">&lt;a@b&gt;</segment></segments></file></files></nzb>"
            ),
            Err(NzbError::InvalidSegment(_))
        ));
        assert!(matches!(
            Nzb::parse(
                "<nzb><files><file><segments><segment bytes=\"1\">&lt;a@b&gt;</segment></segments></file></files></nzb>"
            ),
            Err(NzbError::InvalidSegment(_))
        ));
        assert!(matches!(
            Nzb::parse(
                "<nzb><files><file><segments><segment bytes=\"1\" number=\"1\">&lt;a@b&gt;</segment><segment bytes=\"1\" number=\"1\">&lt;c@d&gt;</segment></segments></file></files></nzb>"
            ),
            Err(NzbError::InvalidSegment(_))
        ));
        assert!(matches!(
            Nzb::parse("<nzb><files><file date=\"bad\"/></files></nzb>"),
            Err(NzbError::InvalidAttribute(_))
        ));
    }

    #[test]
    fn export_stubs_report_not_supported() {
        let nzb = Nzb::parse(SAMPLE).unwrap();
        let exporter = StubNzbExport;
        for target in [ExportTarget::Sabnzbd, ExportTarget::NzbGet] {
            assert_eq!(
                exporter.export(target, &nzb),
                Err(ExportError::NotSupportedYet(target))
            );
            assert!(ErrorToText(&ExportError::NotSupportedYet(target))
                .to_string()
                .contains("not supported yet"));
        }
    }

    struct ErrorToText<'a>(&'a ExportError);
    impl fmt::Display for ErrorToText<'_> {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            fmt::Display::fmt(self.0, f)
        }
    }
}
