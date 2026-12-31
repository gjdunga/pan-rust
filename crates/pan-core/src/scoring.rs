//! Slrn-style score files, article filters, rules, and thread scoring.
//!
//! Ported from Pan's `scorefile`, `filter-info`, `text-match`,
//! `article-filter`, `article-rules`, and `rules-info` units.

use std::collections::BTreeSet;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use regex::RegexBuilder;

/// Score that marks an article or thread as watched.
pub const WATCH_SCORE: i32 = 9999;
/// Score that marks an article or thread as ignored.
pub const IGNORE_SCORE: i32 = -9999;

/// The error for score file parsing.
#[derive(Debug)]
pub enum ScoreError {
    Io(std::io::Error),
    EmptyInclude,
    IncludeDepth,
    InvalidNesting(usize),
    InvalidExpires(usize, String),
    MissingSection(usize),
    NotInSection(usize),
    UnexpectedLine(usize, String),
}

impl fmt::Display for ScoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ScoreError::Io(err) => write!(f, "score file I/O error: {err}"),
            ScoreError::EmptyInclude => f.write_str("include line has no file name"),
            ScoreError::IncludeDepth => f.write_str("score file includes are nested too deeply"),
            ScoreError::InvalidNesting(line) => write!(f, "unexpected '}}' on line {line}"),
            ScoreError::InvalidExpires(line, value) => {
                write!(f, "bad Expires value on line {line}: '{value}'")
            }
            ScoreError::MissingSection(line) => {
                write!(f, "score item before a section on line {line}")
            }
            ScoreError::NotInSection(line) => {
                write!(f, "score line outside a section on line {line}")
            }
            ScoreError::UnexpectedLine(line, value) => {
                write!(f, "unexpected score line on line {line}: '{value}'")
            }
        }
    }
}

impl std::error::Error for ScoreError {}

impl From<std::io::Error> for ScoreError {
    fn from(value: std::io::Error) -> Self {
        ScoreError::Io(value)
    }
}

/// How a `TextMatch` compares a value with its pattern.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MatchKind {
    Contains,
    Is,
    BeginsWith,
    EndsWith,
    Regex,
}

/// A text matcher. It mirrors Pan's `TextMatch` states.
#[derive(Clone, Debug)]
pub struct TextMatch {
    text: String,
    kind: MatchKind,
    case_sensitive: bool,
    negate: bool,
    regex: Option<regex::Regex>,
}

impl PartialEq for TextMatch {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text
            && self.kind == other.kind
            && self.case_sensitive == other.case_sensitive
            && self.negate == other.negate
    }
}

impl Eq for TextMatch {}

impl TextMatch {
    /// Make a text matcher.
    pub fn new(
        text: impl Into<String>,
        kind: MatchKind,
        case_sensitive: bool,
        negate: bool,
    ) -> Self {
        let text = text.into();
        let regex = if kind == MatchKind::Regex {
            RegexBuilder::new(&text)
                .case_insensitive(!case_sensitive)
                .build()
                .ok()
        } else {
            None
        };
        TextMatch {
            text,
            kind,
            case_sensitive,
            negate,
            regex,
        }
    }

    /// The pattern text.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The match kind.
    pub fn kind(&self) -> MatchKind {
        self.kind
    }

    /// True when the match is case sensitive.
    pub fn case_sensitive(&self) -> bool {
        self.case_sensitive
    }

    /// True when the result is negated.
    pub fn negate(&self) -> bool {
        self.negate
    }

    /// Test one value.
    pub fn test(&self, input: &str) -> bool {
        let mut result = false;
        if !input.is_empty() {
            result = match self.kind {
                MatchKind::Regex => self.regex.as_ref().is_some_and(|re| re.is_match(input)),
                MatchKind::Is => compare_equal(input, &self.text, self.case_sensitive),
                MatchKind::BeginsWith => compare_prefix(input, &self.text, self.case_sensitive),
                MatchKind::EndsWith => compare_suffix(input, &self.text, self.case_sensitive),
                MatchKind::Contains => compare_contains(input, &self.text, self.case_sensitive),
            };
        }
        if self.negate {
            !result
        } else {
            result
        }
    }

    /// Make a regex pattern for a matcher.
    pub fn create_regex(input: &str, kind: MatchKind) -> String {
        let mut s = if kind == MatchKind::Regex {
            input.to_string()
        } else {
            quote_regexp(input)
        };
        s = s.trim().to_string();
        if !s.is_empty() {
            if kind == MatchKind::Is || kind == MatchKind::BeginsWith {
                s.insert(0, '^');
            }
            if kind == MatchKind::Is || kind == MatchKind::EndsWith {
                s.push('$');
            }
        }
        s
    }
}

fn compare_equal(a: &str, b: &str, case_sensitive: bool) -> bool {
    if case_sensitive {
        a == b
    } else {
        a.to_lowercase() == b.to_lowercase()
    }
}

fn compare_prefix(a: &str, b: &str, case_sensitive: bool) -> bool {
    if case_sensitive {
        a.starts_with(b)
    } else {
        a.to_lowercase().starts_with(&b.to_lowercase())
    }
}

fn compare_suffix(a: &str, b: &str, case_sensitive: bool) -> bool {
    if case_sensitive {
        a.ends_with(b)
    } else {
        a.to_lowercase().ends_with(&b.to_lowercase())
    }
}

fn compare_contains(a: &str, b: &str, case_sensitive: bool) -> bool {
    if case_sensitive {
        a.contains(b)
    } else {
        a.to_lowercase().contains(&b.to_lowercase())
    }
}

fn quote_regexp(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 8);
    for ch in input.chars() {
        if matches!(
            ch,
            '.' | '^' | '$' | '\\' | '*' | '+' | '?' | '{' | '[' | '|' | '(' | ')'
        ) {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

/// One article filter test.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Filter {
    And(Vec<FilterInfo>),
    Or(Vec<FilterInfo>),
    IsBinary,
    IsCached,
    IsPostedByMe,
    IsRead,
    IsUnread,
    ByteCountGe(u64),
    CrosspostCountGe(u64),
    DaysOldGe(u64),
    LineCountGe(u64),
    ScoreGe(u64),
    Text { header: String, matcher: TextMatch },
}

/// A filter with a negation flag and a body requirement flag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilterInfo {
    pub filter: Filter,
    pub negate: bool,
    pub needs_body: bool,
}

impl FilterInfo {
    /// Make an error/empty filter. It always fails.
    pub fn empty() -> Self {
        FilterInfo {
            filter: Filter::And(Vec::new()),
            negate: true,
            needs_body: false,
        }
    }

    /// Make an AND aggregate.
    pub fn and(children: Vec<FilterInfo>) -> Self {
        FilterInfo {
            filter: Filter::And(children),
            negate: false,
            needs_body: false,
        }
    }

    /// Make an OR aggregate.
    pub fn or(children: Vec<FilterInfo>) -> Self {
        FilterInfo {
            filter: Filter::Or(children),
            negate: false,
            needs_body: false,
        }
    }

    /// Make a text test on one header.
    pub fn text(header: impl Into<String>, matcher: TextMatch) -> Self {
        let header = header.into();
        let needs_body = !is_known_header(&header);
        FilterInfo {
            filter: Filter::Text { header, matcher },
            negate: false,
            needs_body,
        }
    }

    /// Negate this filter.
    pub fn negated(mut self) -> Self {
        self.negate = !self.negate;
        self
    }

    fn aggregates_mut(&mut self) -> Option<&mut Vec<FilterInfo>> {
        match &mut self.filter {
            Filter::And(list) | Filter::Or(list) => Some(list),
            _ => None,
        }
    }

    /// True when the test passes false when no cached body is present.
    pub fn needs_body(&self) -> bool {
        self.needs_body
    }

    /// Test one article.
    pub fn test(&self, article: &ArticleInfo, now: i64) -> bool {
        let pass = match &self.filter {
            Filter::And(children) => {
                let mut pass = true;
                for child in children {
                    if child.needs_body && !article.cached {
                        continue;
                    }
                    if !child.test(article, now) {
                        pass = false;
                        break;
                    }
                }
                pass
            }
            Filter::Or(children) => {
                if children.is_empty() {
                    true
                } else {
                    let mut pass = false;
                    for child in children {
                        if child.needs_body && !article.cached {
                            continue;
                        }
                        if child.test(article, now) {
                            pass = true;
                            break;
                        }
                    }
                    pass
                }
            }
            Filter::IsBinary => article.binary,
            Filter::IsCached => article.cached,
            Filter::IsPostedByMe => article.posted_by_me,
            Filter::IsRead => article.read,
            Filter::IsUnread => !article.read,
            Filter::ByteCountGe(ge) => article.byte_count >= *ge,
            Filter::CrosspostCountGe(ge) => unique_groups(article).len() as u64 >= *ge,
            Filter::DaysOldGe(ge) => {
                now.saturating_sub(article.time_posted) > (*ge as i64).saturating_mul(86400)
            }
            Filter::LineCountGe(ge) => article.line_count >= *ge,
            Filter::ScoreGe(ge) => article.score >= *ge as i64,
            Filter::Text { header, matcher } => test_header(article, header, matcher),
        };
        if self.negate {
            !pass
        } else {
            pass
        }
    }
}

fn is_known_header(header: &str) -> bool {
    [
        "Subject",
        "From",
        "Xref",
        "References",
        "Newsgroups",
        "Message-ID",
    ]
    .iter()
    .any(|known| header.eq_ignore_ascii_case(known))
}

fn unique_groups(article: &ArticleInfo) -> BTreeSet<&str> {
    article.xref_groups.iter().map(String::as_str).collect()
}

fn test_header(article: &ArticleInfo, header: &str, matcher: &TextMatch) -> bool {
    if header.eq_ignore_ascii_case("subject") {
        matcher.test(&article.subject)
    } else if header.eq_ignore_ascii_case("from") {
        matcher.test(&article.author)
    } else if header.eq_ignore_ascii_case("message-id") {
        matcher.test(&article.message_id)
    } else if header.eq_ignore_ascii_case("xref") {
        if matcher.kind() == MatchKind::Contains {
            for group in &article.xref_groups {
                if matcher.test(group) {
                    return true;
                }
            }
            matcher.test("")
        } else {
            let text = article.xref_groups.join(" ");
            matcher.test(&text)
        }
    } else if header.eq_ignore_ascii_case("newsgroups") {
        let groups: Vec<&str> = unique_groups(article).into_iter().collect();
        matcher.test(&groups.join(","))
    } else if header.eq_ignore_ascii_case("references") {
        let refs: Vec<&str> = article.references.iter().map(String::as_str).collect();
        matcher.test(&refs.join(" "))
    } else if article.cached {
        let value = article
            .headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(header))
            .map(|(_, value)| value.as_str())
            .unwrap_or("");
        matcher.test(value)
    } else {
        false
    }
}

/// The article fields used by filters and scoring.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ArticleInfo {
    pub subject: String,
    pub author: String,
    pub message_id: String,
    pub xref_groups: Vec<String>,
    pub references: Vec<String>,
    pub headers: Vec<(String, String)>,
    pub line_count: u64,
    pub byte_count: u64,
    pub time_posted: i64,
    pub score: i64,
    pub cached: bool,
    pub binary: bool,
    pub read: bool,
    pub posted_by_me: bool,
}

impl ArticleInfo {
    /// Add one stored header.
    pub fn set_header(&mut self, name: impl Into<String>, value: impl Into<String>) {
        self.headers.push((name.into(), value.into()));
    }
}

/// One slrn-style scoring rule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScoreItem {
    pub filename: String,
    pub begin_line: usize,
    pub end_line: usize,
    pub name: String,
    pub test: FilterInfo,
    pub value: i32,
    pub value_assign_flag: bool,
    pub expired: bool,
}

/// One score file section.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScoreSection {
    pub name: String,
    pub negate: bool,
    pub groups: Vec<TextMatch>,
    pub items: Vec<ScoreItem>,
}

/// A parsed slrn-style score file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Scorefile {
    sections: Vec<ScoreSection>,
    today: (i64, i64, i64),
}

impl Scorefile {
    /// Parse score text. `filename` is stored on each item.
    pub fn parse(text: &str, filename: &str) -> Result<Self, ScoreError> {
        Self::parse_with_today(text, filename, today_utc())
    }

    /// Parse score text with an explicit current date.
    pub fn parse_with_today(
        text: &str,
        filename: &str,
        today: (i64, i64, i64),
    ) -> Result<Self, ScoreError> {
        let mut scorefile = Scorefile {
            sections: Vec::new(),
            today,
        };
        let mut parser = Parser {
            scorefile: &mut scorefile,
            current_section: None,
            current_item: None,
            test_offsets: Vec::new(),
            depth: 0,
        };
        parser.parse_text(text, Path::new(filename))?;
        for section in &mut scorefile.sections {
            for item in &mut section.items {
                normalize_test(&mut item.test);
            }
        }
        Ok(scorefile)
    }

    /// Parse a score file from disk, following relative `include` lines.
    pub fn parse_file(path: impl AsRef<Path>) -> Result<Self, ScoreError> {
        let path = path.as_ref();
        let text = fs::read_to_string(path)?;
        let mut scorefile = Scorefile {
            sections: Vec::new(),
            today: today_utc(),
        };
        let mut parser = Parser {
            scorefile: &mut scorefile,
            current_section: None,
            current_item: None,
            test_offsets: Vec::new(),
            depth: 0,
        };
        parser.parse_text(&text, path)?;
        for section in &mut scorefile.sections {
            for item in &mut section.items {
                normalize_test(&mut item.test);
            }
        }
        Ok(scorefile)
    }

    /// All sections.
    pub fn sections(&self) -> &[ScoreSection] {
        &self.sections
    }

    /// Sections that match a group name.
    pub fn matching_sections(&self, group: &str) -> Vec<&ScoreSection> {
        let mut matching = Vec::new();
        for section in &self.sections {
            for matcher in &section.groups {
                let mut matched = matcher.test(group);
                if section.negate {
                    matched = !matched;
                }
                if matched {
                    matching.push(section);
                    break;
                }
            }
        }
        matching
    }

    /// Score one article for a group. Expired items are skipped. An assign
    /// item returns its value immediately.
    pub fn score_article(&self, group: &str, article: &ArticleInfo, now: i64) -> i32 {
        let mut score: i32 = 0;
        for section in self.matching_sections(group) {
            for item in &section.items {
                if item.expired || !item.test.test(article, now) {
                    continue;
                }
                if item.value_assign_flag {
                    return item.value;
                }
                score = score.wrapping_add(item.value);
            }
        }
        score
    }

    /// The score items that apply to one article, up to and including an
    /// assign item.
    pub fn get_article_scores(
        &self,
        group: &str,
        article: &ArticleInfo,
        now: i64,
    ) -> Vec<&ScoreItem> {
        let mut hits = Vec::new();
        for section in self.matching_sections(group) {
            for item in &section.items {
                if item.expired || !item.test.test(article, now) {
                    continue;
                }
                hits.push(item);
                if item.value_assign_flag {
                    return hits;
                }
            }
        }
        hits
    }

    /// Make text for one slrn-style score entry.
    pub fn build_score_string(
        section_wildmat: &str,
        score_value: i32,
        score_assign_flag: bool,
        lifespan_days: i64,
        all_items_must_be_true: bool,
        items: &[AddItem],
    ) -> String {
        build_score_string_at(
            section_wildmat,
            score_value,
            score_assign_flag,
            lifespan_days,
            all_items_must_be_true,
            items,
            unix_now(),
        )
    }
}

/// One item used to build a score entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddItem {
    pub on: bool,
    pub negate: bool,
    pub key: String,
    pub value: String,
}

impl AddItem {
    /// Make an enabled item.
    pub fn new(key: impl Into<String>, value: impl Into<String>) -> Self {
        AddItem {
            on: true,
            negate: false,
            key: key.into(),
            value: value.into(),
        }
    }
}

/// Make text for one slrn-style score entry with a fixed clock.
pub fn build_score_string_at(
    section_wildmat: &str,
    score_value: i32,
    score_assign_flag: bool,
    lifespan_days: i64,
    all_items_must_be_true: bool,
    items: &[AddItem],
    now: i64,
) -> String {
    let section = if section_wildmat.is_empty() {
        "*"
    } else {
        section_wildmat
    };
    let mut out = String::new();
    out.push_str("%BOS\n");
    out.push_str(&format!("%Score created by pan-rs on {now}\n"));
    out.push_str(&format!("[{section}]\n"));
    out.push_str(&format!(
        "Score{} {}{}\n",
        if all_items_must_be_true { ":" } else { "::" },
        if score_assign_flag { "=" } else { "" },
        score_value
    ));
    if lifespan_days > 0 {
        let expire = now.saturating_add(lifespan_days.saturating_mul(86400));
        let (y, m, d) = ymd_from_unix(expire);
        out.push_str(&format!("Expires: {m}/{d}/{y}\n"));
    }
    for item in items {
        if !item.value.is_empty() {
            out.push_str(if item.on { "" } else { "%" });
            if item.negate {
                out.push('~');
            }
            out.push_str(&format!("{}: {}\n", item.key, item.value));
        }
    }
    out.push_str("%EOS");
    out
}

/// Items for a thread score entry. The target and descendants match by
/// Message-ID or References.
pub fn thread_score_items(target_message_id: &str) -> Vec<AddItem> {
    let message_id = TextMatch::create_regex(target_message_id, MatchKind::Is);
    let references = TextMatch::create_regex(target_message_id, MatchKind::Contains);
    vec![
        AddItem::new("Message-ID", message_id),
        AddItem::new("References", references),
    ]
}

/// Build a watch or ignore entry for a thread.
pub fn thread_score_entry(message_id: &str, score: i32, lifespan_days: i64) -> String {
    let items = thread_score_items(message_id);
    Scorefile::build_score_string("*", score, true, lifespan_days, false, &items)
}

fn normalize_test(test: &mut FilterInfo) {
    if let Filter::And(list) | Filter::Or(list) = &mut test.filter {
        if list.len() == 1 {
            let mut single = list.pop().unwrap();
            normalize_test(&mut single);
            *test = single;
        } else {
            for child in list {
                normalize_test(child);
            }
        }
    }
}

fn slrn_fix_regexp(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 10);
    out.push('^');
    for ch in input.chars() {
        if ch == '.' || ch == '+' {
            out.push('\\');
        } else if ch == '*' {
            out.push('.');
        }
        out.push(ch);
    }
    if !out.ends_with('$') {
        out.push('$');
    }
    out
}

fn make_groups(name: &str) -> Vec<TextMatch> {
    let mut out = Vec::new();
    let rest = name.strip_prefix('~').unwrap_or(name);
    for token in rest.split(|ch: char| ch == ',' || ch.is_whitespace()) {
        if token.is_empty() {
            continue;
        }
        let pattern = slrn_fix_regexp(token);
        if RegexBuilder::new(&pattern).build().is_ok() {
            out.push(TextMatch::new(pattern, MatchKind::Regex, true, false));
        }
    }
    out
}

fn filter_at_mut<'a>(root: &'a mut FilterInfo, offsets: &[usize]) -> Option<&'a mut FilterInfo> {
    if let Some((&index, rest)) = offsets.split_first() {
        let list = root.aggregates_mut()?;
        let child = list.get_mut(index)?;
        filter_at_mut(child, rest)
    } else {
        Some(root)
    }
}

struct Parser<'a> {
    scorefile: &'a mut Scorefile,
    current_section: Option<usize>,
    current_item: Option<usize>,
    test_offsets: Vec<usize>,
    depth: usize,
}

impl<'a> Parser<'a> {
    fn parse_text(&mut self, text: &str, path: &Path) -> Result<(), ScoreError> {
        if self.depth > 16 {
            return Err(ScoreError::IncludeDepth);
        }
        self.depth += 1;
        let filename = path.display().to_string();
        for (index, raw_line) in text.lines().enumerate() {
            let line_number = index + 1;
            self.parse_line(raw_line.trim(), &filename, line_number, path)?;
        }
        self.depth -= 1;
        Ok(())
    }

    fn get_current_item_mut(&mut self) -> Option<&mut ScoreItem> {
        let section = self.current_section?;
        let item = self.current_item?;
        self.scorefile
            .sections
            .get_mut(section)?
            .items
            .get_mut(item)
    }

    fn update_end_line(&mut self, line_number: usize) {
        if let Some(item) = self.get_current_item_mut() {
            item.end_line = line_number;
        }
    }

    fn get_section_index(&mut self, name: &str) -> Option<usize> {
        if name.is_empty() {
            return None;
        }
        if let Some(index) = self
            .scorefile
            .sections
            .iter()
            .position(|section| section.name == name)
        {
            return Some(index);
        }
        let negate = name.starts_with('~');
        let groups = make_groups(name);
        self.scorefile.sections.push(ScoreSection {
            name: name.to_string(),
            negate,
            groups,
            items: Vec::new(),
        });
        Some(self.scorefile.sections.len() - 1)
    }

    fn has_expired(&self, value: &str) -> Option<bool> {
        let value = value.trim();
        if value.is_empty() {
            return Some(false);
        }
        let (m, d, y) = if let Some(parts) = parse_date_parts(value, '/') {
            let (mm, dd, yyyy) = parts;
            (mm, dd, yyyy)
        } else if let Some(parts) = parse_date_parts(value, '-') {
            let (dd, mm, yyyy) = parts;
            (mm, dd, yyyy)
        } else {
            return None;
        };
        if d > 31 || m > 12 || y < 1900 {
            return None;
        }
        let score_time = (y - 1900) * 10000 + (m - 1) * 100 + d;
        let (ty, tm, td) = self.scorefile.today;
        let today = (ty - 1900) * 10000 + (tm - 1) * 100 + td;
        Some(score_time <= today)
    }

    fn parse_line(
        &mut self,
        line: &str,
        filename: &str,
        line_number: usize,
        path: &Path,
    ) -> Result<(), ScoreError> {
        if line.is_empty() || line.starts_with('%') || line.starts_with('#') {
            return Ok(());
        }

        if let Some(rest) = strip_prefix_ci(line, "include ") {
            self.update_end_line(line_number);
            let include = rest.trim();
            if include.is_empty() {
                return Err(ScoreError::EmptyInclude);
            }
            let include_path = PathBuf::from(include);
            let include_path = if include_path.is_absolute() {
                include_path
            } else {
                path.parent().unwrap_or(Path::new(".")).join(include_path)
            };
            let text = fs::read_to_string(&include_path)?;
            return self.parse_text(&text, &include_path);
        }

        if let Some(rest) = line.strip_prefix('[') {
            let name = match rest.find(']') {
                Some(end) => rest[..end].trim(),
                None => rest.trim(),
            };
            self.current_section = self.get_section_index(name);
            self.current_item = None;
            self.test_offsets.clear();
            return Ok(());
        }

        if let Some(rest) = strip_prefix_ci(line, "Score:") {
            let Some(section_index) = self.current_section else {
                return Err(ScoreError::NotInSection(line_number));
            };
            let all_tests_must_pass = rest.is_empty() || !rest.starts_with(':');
            let mut rest = rest;
            if !all_tests_must_pass {
                rest = &rest[1..];
            }
            let rest = rest.trim_start();
            let (value_assign_flag, rest) = match rest.strip_prefix('=') {
                Some(rest) => (true, rest),
                None => (false, rest),
            };
            let rest = rest.trim_start();
            let value = parse_leading_i32(rest);
            let name = match rest.find('#') {
                Some(hash) => {
                    let after = &rest[hash + 1..];
                    let end = after.find('%').unwrap_or(after.len());
                    after[..end].trim().to_string()
                }
                None => String::new(),
            };
            let item = ScoreItem {
                filename: filename.to_string(),
                begin_line: line_number,
                end_line: line_number,
                name,
                test: if all_tests_must_pass {
                    FilterInfo::and(Vec::new())
                } else {
                    FilterInfo::or(Vec::new())
                },
                value,
                value_assign_flag,
                expired: false,
            };
            let section = self
                .scorefile
                .sections
                .get_mut(section_index)
                .ok_or(ScoreError::MissingSection(line_number))?;
            section.items.push(item);
            self.current_item = Some(section.items.len() - 1);
            self.test_offsets.clear();
            return Ok(());
        }

        let Some(section_index) = self.current_section else {
            return Err(ScoreError::NotInSection(line_number));
        };
        let Some(item_index) = self.current_item else {
            return Err(ScoreError::UnexpectedLine(line_number, line.to_string()));
        };

        if let Some(rest) = line.strip_prefix("{:") {
            self.update_end_line(line_number);
            let all_tests_must_pass = rest.is_empty() || !rest.starts_with(':');
            let child = if all_tests_must_pass {
                FilterInfo::and(Vec::new())
            } else {
                FilterInfo::or(Vec::new())
            };
            let offsets = self.test_offsets.clone();
            let item = self
                .scorefile
                .sections
                .get_mut(section_index)
                .and_then(|section| section.items.get_mut(item_index))
                .ok_or(ScoreError::MissingSection(line_number))?;
            let parent = filter_at_mut(&mut item.test, &offsets)
                .ok_or(ScoreError::InvalidNesting(line_number))?;
            let Some(list) = parent.aggregates_mut() else {
                return Err(ScoreError::InvalidNesting(line_number));
            };
            let offset = list.len();
            list.push(child);
            self.test_offsets.push(offset);
            return Ok(());
        }

        if line.starts_with('}') {
            self.update_end_line(line_number);
            if self.test_offsets.pop().is_none() {
                return Err(ScoreError::InvalidNesting(line_number));
            }
            return Ok(());
        }

        if let Some(rest) = strip_prefix_ci(line, "Expires:") {
            self.update_end_line(line_number);
            let value = rest.trim();
            let expired = self
                .has_expired(value)
                .ok_or_else(|| ScoreError::InvalidExpires(line_number, value.to_string()))?;
            if expired {
                if let Some(item) = self.get_current_item_mut() {
                    item.expired = true;
                }
            }
            return Ok(());
        }

        let Some((delimiter_index, case_sensitive)) = find_delimiter(line) else {
            return Err(ScoreError::UnexpectedLine(line_number, line.to_string()));
        };
        self.update_end_line(line_number);

        let mut work = line;
        let original_negate = match work.strip_prefix('~') {
            Some(rest) => {
                work = rest;
                true
            }
            None => false,
        };
        let (key, value) = split_at_delimiter(work, delimiter_index - usize::from(original_negate));
        let key = key.trim();
        let value = value.trim();
        let lower = key.to_ascii_lowercase();
        let mut negate = original_negate;
        let filter = match lower.as_str() {
            "lines" => Filter::LineCountGe(parse_leading_u64(value).saturating_add(1)),
            "bytes" => Filter::ByteCountGe(parse_leading_u64(value).saturating_add(1)),
            "age" => {
                let le = parse_leading_u64(value);
                negate = !negate;
                Filter::DaysOldGe(le.saturating_add(1))
            }
            "has-body" => {
                if value == "0" {
                    negate = !negate;
                }
                Filter::IsCached
            }
            _ => Filter::Text {
                header: key.to_string(),
                matcher: TextMatch::new(value, MatchKind::Regex, case_sensitive, false),
            },
        };
        let needs_body = matches!(
            &filter,
            Filter::Text { header, .. } if !is_known_header(header)
        );
        let child = FilterInfo {
            filter,
            negate,
            needs_body,
        };
        let offsets = self.test_offsets.clone();
        let item = self
            .scorefile
            .sections
            .get_mut(section_index)
            .and_then(|section| section.items.get_mut(item_index))
            .ok_or(ScoreError::MissingSection(line_number))?;
        let parent = filter_at_mut(&mut item.test, &offsets)
            .ok_or(ScoreError::InvalidNesting(line_number))?;
        let Some(list) = parent.aggregates_mut() else {
            return Err(ScoreError::InvalidNesting(line_number));
        };
        list.push(child);
        Ok(())
    }
}

fn strip_prefix_ci<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    if text.len() >= prefix.len() && text[..prefix.len()].eq_ignore_ascii_case(prefix) {
        Some(&text[prefix.len()..])
    } else {
        None
    }
}

fn find_delimiter(line: &str) -> Option<(usize, bool)> {
    let bytes = line.as_bytes();
    for (index, byte) in bytes.iter().enumerate() {
        if *byte == b':' {
            return Some((index, false));
        }
        if *byte == b'=' {
            return Some((index, true));
        }
    }
    None
}

fn split_at_delimiter(work: &str, index: usize) -> (&str, &str) {
    if index < work.len() {
        let delimiter = &work[index..index + 1];
        if delimiter == ":" || delimiter == "=" {
            return (&work[..index], &work[index + 1..]);
        }
    }
    // Delimiter was on a leading '~' that we removed. Find it again.
    match find_delimiter(work) {
        Some((index, _)) => (&work[..index], &work[index + 1..]),
        None => (work, ""),
    }
}

fn parse_leading_i32(text: &str) -> i32 {
    let bytes = text.as_bytes();
    let mut end = 0;
    if end < bytes.len() && (bytes[end] == b'-' || bytes[end] == b'+') {
        end += 1;
    }
    let digits_start = end;
    while end < bytes.len() && bytes[end].is_ascii_digit() {
        end += 1;
    }
    if end == digits_start {
        return 0;
    }
    text[..end].parse().unwrap_or(0)
}

fn parse_leading_u64(text: &str) -> u64 {
    let bytes = text.as_bytes();
    let mut end = 0;
    while end < bytes.len() && bytes[end].is_ascii_digit() {
        end += 1;
    }
    if end == 0 {
        return 0;
    }
    text[..end].parse().unwrap_or(0)
}

fn parse_date_parts(value: &str, separator: char) -> Option<(i64, i64, i64)> {
    let mut parts = value.split(separator);
    let a = parts.next()?.trim().parse::<i64>().ok()?;
    let b = parts.next()?.trim().parse::<i64>().ok()?;
    let c = parts.next()?.trim().parse::<i64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((a, b, c))
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn today_utc() -> (i64, i64, i64) {
    ymd_from_unix(unix_now())
}

fn ymd_from_unix(secs: i64) -> (i64, i64, i64) {
    let days = secs.div_euclid(86400);
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    if month <= 2 {
        year += 1;
    }
    (year, month, day)
}

/// One article-list action rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleKind {
    MarkRead,
    AutoCache,
    AutoDownload,
    DeleteArticle,
}

/// A rule that fires when an article score is inside a range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rule {
    pub kind: RuleKind,
    pub low: i32,
    pub high: i32,
}

impl Rule {
    /// Make a rule with score bounds.
    pub fn new(kind: RuleKind, low: i32, high: i32) -> Self {
        Rule { kind, low, high }
    }

    /// True when the score is inside the range.
    pub fn matches(&self, score: i32) -> bool {
        score >= self.low && score <= self.high
    }
}

/// The actions selected by rules for one article.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RuleOutcome {
    pub mark_read: bool,
    pub auto_cache: bool,
    pub auto_download: bool,
    pub delete: bool,
}

/// Article-list rules with auto cache/download read flags.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RuleSet {
    pub rules: Vec<Rule>,
    pub auto_cache_mark_read: bool,
    pub auto_download_mark_read: bool,
}

impl RuleSet {
    /// Apply all rules to one score.
    pub fn apply(&self, score: i32) -> RuleOutcome {
        let mut outcome = RuleOutcome::default();
        for rule in &self.rules {
            if !rule.matches(score) {
                continue;
            }
            match rule.kind {
                RuleKind::MarkRead => outcome.mark_read = true,
                RuleKind::AutoCache => {
                    outcome.auto_cache = true;
                    if self.auto_cache_mark_read {
                        outcome.mark_read = true;
                    }
                }
                RuleKind::AutoDownload => {
                    outcome.auto_download = true;
                    if self.auto_download_mark_read {
                        outcome.mark_read = true;
                    }
                }
                RuleKind::DeleteArticle => outcome.delete = true,
            }
        }
        outcome
    }
}

/// Split articles into pass and fail lists for one filter.
pub fn filter_articles<'a>(
    articles: &'a [ArticleInfo],
    filter: &FilterInfo,
    now: i64,
) -> (Vec<&'a ArticleInfo>, Vec<&'a ArticleInfo>) {
    let mut pass = Vec::new();
    let mut fail = Vec::new();
    for article in articles {
        if filter.test(article, now) {
            pass.push(article);
        } else {
            fail.push(article);
        }
    }
    (pass, fail)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCORE_TEXT: &str = "\n\
[news.software.readers]\n\
   Score: =1000\n\
   % All pan articles are good\n\
   Subject: pan\n\
\n\
   score: =900\n\
   % and slrn's not bad either\n\
   Subject: slrn\n\
\n\
   Score: 9999\n\
   %% Test the Has-Body keyword: mark anything cached as Watched.\n\
   Has-Body: 1\n\
\n\
   Score:: -100\n\
   # Let's try some other tests.  score down short articles.\n\
   ~Lines: 10\n\
   ~Bytes: 80\n\
\n\
   Score: 222\n\
   % Test the Age keyword: Raise the score of anything posted yesterday or today.\n\
   Age: 1\n\
\n\
   Score: -333\n\
   %% Test negated age: Lower the score of anything more than a week old.\n\
   ~Age: 7\n\
\n\
   Score: -9999\n\
   %% Test ands\n\
   Xref: advocacy\n\
   ~From= Linus\n\
\n\
[alt.religion.kibology, comp.lang.*]\n\
\n\
   Score:: -1000\n\
   ~Subject: \\c[a-z]\n\
   {:\n\
     Subject: ^Re:\n\
     ~Subject: ^Re:.*\\c[a-z]\n\
   }\n\
   {::\n\
     Subject: ^Fwd:\n\
     ~Subject= ^Fwd:.*\\c[a-z]\n\
   }\n\
\n\
[alt.filters]\n\
   Score: -10\n\
   foo: filter\n";

    fn item_is_text(item: &ScoreItem) -> Option<(String, TextMatch)> {
        match &item.test.filter {
            Filter::Text { header, matcher } => Some((header.clone(), matcher.clone())),
            _ => None,
        }
    }

    #[test]
    fn scorefile_matches_pan_cases() {
        let scorefile = Scorefile::parse(SCORE_TEXT, "/home/charles/News/Score").unwrap();
        let sections = scorefile.sections();
        assert_eq!(sections.len(), 3);

        let section = &sections[0];
        assert!(!section.negate);
        assert_eq!(section.name, "news.software.readers");
        assert_eq!(section.items.len(), 7);

        let item = &section.items[0];
        assert_eq!(item.filename, "/home/charles/News/Score");
        assert_eq!(item.begin_line, 3);
        assert_eq!(item.end_line, 5);
        assert_eq!(item.value, 1000);
        assert!(item.value_assign_flag);
        assert!(!item.expired);
        let (header, matcher) = item_is_text(item).unwrap();
        assert_eq!(header, "Subject");
        assert_eq!(matcher.kind(), MatchKind::Regex);
        assert!(!matcher.case_sensitive());
        assert!(!matcher.negate());
        assert_eq!(matcher.text(), "pan");

        let item = &section.items[1];
        assert_eq!(item.begin_line, 7);
        assert_eq!(item.end_line, 9);
        assert_eq!(item.value, 900);
        assert!(item.value_assign_flag);
        let (header, matcher) = item_is_text(item).unwrap();
        assert_eq!(header, "Subject");
        assert!(!matcher.case_sensitive());
        assert_eq!(matcher.text(), "slrn");

        let item = &section.items[2];
        assert_eq!(item.begin_line, 11);
        assert_eq!(item.end_line, 13);
        assert_eq!(item.value, 9999);
        assert!(!item.value_assign_flag);
        assert_eq!(item.test.filter, Filter::IsCached);
        assert!(!item.test.needs_body());

        let item = &section.items[3];
        assert_eq!(item.begin_line, 15);
        assert_eq!(item.end_line, 18);
        assert_eq!(item.value, -100);
        match &item.test.filter {
            Filter::Or(children) => {
                assert_eq!(children.len(), 2);
                assert_eq!(children[0].filter, Filter::LineCountGe(11));
                assert!(children[0].negate);
                assert_eq!(children[1].filter, Filter::ByteCountGe(81));
                assert!(children[1].negate);
            }
            other => panic!("expected OR, got {other:?}"),
        }

        let item = &section.items[4];
        assert_eq!(item.begin_line, 20);
        assert_eq!(item.end_line, 22);
        assert_eq!(item.value, 222);
        assert!(item.test.negate);
        assert_eq!(item.test.filter, Filter::DaysOldGe(2));

        let item = &section.items[5];
        assert_eq!(item.begin_line, 24);
        assert_eq!(item.end_line, 26);
        assert_eq!(item.value, -333);
        assert!(!item.test.negate);
        assert_eq!(item.test.filter, Filter::DaysOldGe(8));

        let item = &section.items[6];
        assert_eq!(item.filename, "/home/charles/News/Score");
        assert_eq!(item.begin_line, 28);
        assert_eq!(item.end_line, 31);
        assert_eq!(item.value, -9999);
        match &item.test.filter {
            Filter::And(children) => {
                assert_eq!(children.len(), 2);
                let (header, matcher) = item_is_text(&ScoreItem {
                    test: children[0].clone(),
                    ..item.clone()
                })
                .unwrap();
                assert_eq!(header, "Xref");
                assert!(!children[0].negate);
                assert_eq!(matcher.kind(), MatchKind::Regex);
                assert!(!matcher.case_sensitive());
                assert_eq!(matcher.text(), "advocacy");
                let (header, matcher) = item_is_text(&ScoreItem {
                    test: children[1].clone(),
                    ..item.clone()
                })
                .unwrap();
                assert_eq!(header, "From");
                assert!(children[1].negate);
                assert_eq!(matcher.kind(), MatchKind::Regex);
                assert!(matcher.case_sensitive());
                assert_eq!(matcher.text(), "Linus");
            }
            other => panic!("expected AND, got {other:?}"),
        }

        let section = &sections[1];
        assert!(!section.negate);
        assert_eq!(section.name, "alt.religion.kibology, comp.lang.*");
        assert_eq!(section.items.len(), 1);
        assert_eq!(section.groups.len(), 2);
        assert_eq!(section.groups[0].kind(), MatchKind::Regex);
        assert!(section.groups[0].case_sensitive());
        assert!(!section.groups[0].negate());
        assert_eq!(section.groups[0].text(), "^alt\\.religion\\.kibology$");
        assert_eq!(section.groups[1].text(), "^comp\\.lang\\..*$");

        let item = &section.items[0];
        assert_eq!(item.begin_line, 35);
        assert_eq!(item.end_line, 44);
        assert_eq!(item.value, -1000);
        assert!(!item.value_assign_flag);
        match &item.test.filter {
            Filter::Or(children) => {
                assert_eq!(children.len(), 3);
                let (_, m0) = item_is_text(&ScoreItem {
                    test: children[0].clone(),
                    ..item.clone()
                })
                .unwrap();
                assert!(children[0].negate);
                assert_eq!(m0.text(), "\\c[a-z]");

                assert!(matches!(&children[1].filter, Filter::And(v) if v.len() == 2));
                let and = match &children[1].filter {
                    Filter::And(v) => v,
                    _ => unreachable!(),
                };
                let (_, m1) = item_is_text(&ScoreItem {
                    test: and[0].clone(),
                    ..item.clone()
                })
                .unwrap();
                assert!(!and[0].negate);
                assert!(!m1.case_sensitive());
                assert_eq!(m1.text(), "^Re:");
                let (_, m2) = item_is_text(&ScoreItem {
                    test: and[1].clone(),
                    ..item.clone()
                })
                .unwrap();
                assert!(and[1].negate);
                assert!(!m2.case_sensitive());
                assert_eq!(m2.text(), "^Re:.*\\c[a-z]");

                assert!(matches!(&children[2].filter, Filter::Or(v) if v.len() == 2));
                let or2 = match &children[2].filter {
                    Filter::Or(v) => v,
                    _ => unreachable!(),
                };
                let (_, m3) = item_is_text(&ScoreItem {
                    test: or2[0].clone(),
                    ..item.clone()
                })
                .unwrap();
                assert!(!or2[0].negate);
                assert!(!m3.case_sensitive());
                assert_eq!(m3.text(), "^Fwd:");
                let (_, m4) = item_is_text(&ScoreItem {
                    test: or2[1].clone(),
                    ..item.clone()
                })
                .unwrap();
                assert!(or2[1].negate);
                assert!(m4.case_sensitive());
                assert_eq!(m4.text(), "^Fwd:.*\\c[a-z]");
            }
            other => panic!("expected OR aggregate, got {other:?}"),
        }

        let section = &sections[2];
        assert!(!section.negate);
        assert_eq!(section.name, "alt.filters");
        assert_eq!(section.items.len(), 1);
        assert!(section.items[0].test.needs_body());
    }

    #[test]
    fn scorefile_reports_bad_lines_and_expires() {
        assert!(Scorefile::parse("Score: 1\n", "x").is_err());
        assert!(Scorefile::parse("[a]\nSubject: x\n", "x").is_err());

        let text = "[a]\nScore: 5\nExpires: 01/01/2000\nSubject: x\n";
        let scorefile = Scorefile::parse_with_today(text, "x", (2026, 12, 31)).unwrap();
        assert!(scorefile.sections()[0].items[0].expired);

        let text = "[a]\nScore: 5\nExpires: 31-12-2030\nSubject: x\n";
        let scorefile = Scorefile::parse_with_today(text, "x", (2026, 12, 31)).unwrap();
        assert!(!scorefile.sections()[0].items[0].expired);

        let text = "[a]\nScore: 5\nExpires: nonsense\nSubject: x\n";
        assert!(Scorefile::parse(text, "x").is_err());
    }

    #[test]
    fn matching_sections_and_scoring_work() {
        let text = "\
[news.software.readers]\n\
Score: 10\n\
Subject: pan\n\
[alt.religion.kibology, comp.lang.*]\n\
Score: =1000\n\
Subject: rust\n\
[alt.filters]\n\
Score: -10\n\
Subject: pan\n\
[~alt.binaries.*]\n\
Score: 5\n\
Subject: keep\n";
        let scorefile = Scorefile::parse_with_today(text, "test", (2026, 12, 31)).unwrap();
        assert_eq!(
            scorefile.matching_sections("news.software.readers").len(),
            2
        );
        assert_eq!(scorefile.matching_sections("comp.lang.rust").len(), 2);
        assert!(scorefile.matching_sections("alt.binaries.test").is_empty());

        let article = ArticleInfo {
            subject: "Pan rules".to_string(),
            message_id: "<a@b.c>".to_string(),
            cached: true,
            ..Default::default()
        };
        assert_eq!(
            scorefile.score_article("news.software.readers", &article, 0),
            10
        );
        assert_eq!(scorefile.score_article("alt.filters", &article, 0), -10);

        let rust_article = ArticleInfo {
            subject: "Rust news".to_string(),
            ..article.clone()
        };
        // assign rule returns 1000 and stops
        assert_eq!(
            scorefile.score_article("comp.lang.rust", &rust_article, 0),
            1000
        );
        let hits = scorefile.get_article_scores("comp.lang.rust", &rust_article, 0);
        assert_eq!(hits.len(), 1);
        assert!(hits[0].value_assign_flag);

        let expired = Scorefile::parse_with_today(
            "[a]\nScore: 99\nExpires: 01/01/2000\nSubject: pan\n",
            "x",
            (2026, 12, 31),
        )
        .unwrap();
        assert_eq!(expired.score_article("a", &article, 0), 0);
    }

    #[test]
    fn filters_evaluate_articles() {
        let now = 1_000_000_000_i64;
        let article = ArticleInfo {
            subject: "Re: Rust release".to_string(),
            author: "Linus <linus@example.org>".to_string(),
            message_id: "<a@b.c>".to_string(),
            xref_groups: vec!["comp.lang.rust".to_string(), "alt.test".to_string()],
            references: vec!["<root@b.c>".to_string()],
            headers: vec![("X-Custom".to_string(), "body-header".to_string())],
            line_count: 20,
            byte_count: 100,
            time_posted: now - 3600,
            score: 5,
            cached: true,
            binary: true,
            read: false,
            posted_by_me: true,
        };
        let text = "\
[comp.lang.*]\n\
Score: 7\n\
Subject: ^re:\n\
~Lines: 30\n\
~Bytes: 200\n\
Age: 1\n\
Xref: rust\n\
Newsgroups: alt\\.test\n\
~Message-ID: root\n\
{: \n\
  From: linus\n\
  Has-Body: 1\n\
}\n";
        let scorefile = Scorefile::parse_with_today(text, "x", (2026, 12, 31)).unwrap();
        assert_eq!(scorefile.score_article("comp.lang.rust", &article, now), 7);

        let bad = ArticleInfo {
            subject: "Other".to_string(),
            ..article.clone()
        };
        assert_eq!(scorefile.score_article("comp.lang.rust", &bad, now), 0);

        assert!(FilterInfo::empty().negate);
        assert!(!FilterInfo::empty().test(&article, now));

        let matcher = TextMatch::new("^hello", MatchKind::Regex, false, false);
        assert!(matcher.test("Hello world"));
        assert!(!TextMatch::new("hello", MatchKind::Is, false, false).test("hello world"));
        assert!(TextMatch::new("hello", MatchKind::BeginsWith, false, false).test("HELLO world"));
        assert!(TextMatch::new("world", MatchKind::EndsWith, false, false).test("hello WORLD"));
        assert!(TextMatch::new("lo wo", MatchKind::Contains, true, false).test("hello world"));

        let custom = FilterInfo::text(
            "X-Custom",
            TextMatch::new("body-header", MatchKind::Contains, true, false),
        );
        assert!(custom.needs_body());
        assert!(custom.test(&article, now));
        let uncached = ArticleInfo {
            cached: false,
            ..article.clone()
        };
        // Unknown header tests are skipped in AND (assumed pass), skipped in
        // OR (assumed fail), and fail directly when not cached.
        assert!(FilterInfo::and(vec![custom.clone()]).test(&uncached, now));
        assert!(!FilterInfo::or(vec![custom.clone()]).test(&uncached, now));
        assert!(!custom.test(&uncached, now));

        let articles = vec![article.clone(), bad];
        let (pass, fail) = filter_articles(
            &articles,
            &FilterInfo::text(
                "Subject",
                TextMatch::new("Rust", MatchKind::Contains, false, false),
            ),
            now,
        );
        assert_eq!(pass.len(), 1);
        assert_eq!(fail.len(), 1);
    }

    #[test]
    fn watch_ignore_and_thread_scoring() {
        assert_eq!(WATCH_SCORE, 9999);
        assert_eq!(IGNORE_SCORE, -9999);
        let items = thread_score_items("<root@example.org>");
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].key, "Message-ID");
        assert_eq!(items[0].value, "^<root@example\\.org>$");
        assert_eq!(items[1].key, "References");
        assert_eq!(items[1].value, "<root@example\\.org>");

        let watch = thread_score_entry("<root@example.org>", WATCH_SCORE, 0);
        let ignore = thread_score_entry("<junk@example.org>", IGNORE_SCORE, 0);
        let scorefile =
            Scorefile::parse_with_today(&format!("{watch}\n{ignore}\n"), "score", (2026, 12, 31))
                .unwrap();

        let root = ArticleInfo {
            message_id: "<root@example.org>".to_string(),
            ..Default::default()
        };
        let child = ArticleInfo {
            message_id: "<child@example.org>".to_string(),
            references: vec!["<root@example.org>".to_string()],
            ..Default::default()
        };
        let other = ArticleInfo {
            message_id: "<other@example.org>".to_string(),
            ..Default::default()
        };
        let junk = ArticleInfo {
            message_id: "<junk@example.org>".to_string(),
            ..Default::default()
        };
        let now = 0;
        assert_eq!(scorefile.score_article("alt.test", &root, now), WATCH_SCORE);
        assert_eq!(
            scorefile.score_article("alt.test", &child, now),
            WATCH_SCORE
        );
        assert_eq!(scorefile.score_article("alt.test", &other, now), 0);
        assert_eq!(
            scorefile.score_article("alt.test", &junk, now),
            IGNORE_SCORE
        );

        let entry = Scorefile::build_score_string("*", 10, false, 30, true, &items);
        assert!(entry.starts_with("%BOS\n"));
        assert!(entry.contains("[*]\nScore: 10\nExpires: "));
        assert!(entry.contains("Message-ID: ^<root@example\\.org>$\n"));
        assert!(entry.ends_with("%EOS"));
    }

    #[test]
    fn rules_apply_score_bounds_and_flags() {
        let mut rules = RuleSet {
            rules: vec![
                Rule::new(RuleKind::MarkRead, 0, 5),
                Rule::new(RuleKind::AutoCache, 6, 100),
                Rule::new(RuleKind::AutoDownload, 50, 100),
                Rule::new(RuleKind::DeleteArticle, -100, -1),
            ],
            auto_cache_mark_read: true,
            auto_download_mark_read: false,
        };
        assert_eq!(rules.apply(-50).delete, true);
        assert_eq!(rules.apply(0).mark_read, true);
        let outcome = rules.apply(10);
        assert!(outcome.auto_cache);
        assert!(outcome.mark_read);
        assert!(!outcome.auto_download);
        let outcome = rules.apply(75);
        assert!(outcome.auto_cache && outcome.auto_download && outcome.mark_read);
        assert!(!outcome.delete);

        rules.auto_download_mark_read = true;
        rules.auto_cache_mark_read = false;
        let outcome = rules.apply(60);
        assert!(outcome.mark_read);
        assert!(outcome.auto_cache);
    }

    #[test]
    fn include_reads_relative_files() {
        let dir = std::env::temp_dir().join(format!(
            "pan-rs-scoring-{}-{}",
            std::process::id(),
            unix_now()
        ));
        fs::create_dir_all(&dir).unwrap();
        let main = dir.join("Score");
        let extra = dir.join("extra.rules");
        fs::write(&extra, "[alt.test]\nScore: 42\nSubject: included\n").unwrap();
        fs::write(&main, "include extra.rules\n").unwrap();
        let scorefile = Scorefile::parse_file(&main).unwrap();
        let article = ArticleInfo {
            subject: "included".to_string(),
            ..Default::default()
        };
        assert_eq!(scorefile.score_article("alt.test", &article, 0), 42);
        let _ = fs::remove_dir_all(&dir);
    }
}
