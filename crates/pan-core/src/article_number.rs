//! Article Number and Article Count types.
//!
//! `ArticleNumber` is a group-local article number. `ArticleCount` is a count
//! of articles. Both wrap an unsigned 64-bit number. Parsing is strict: only
//! decimal digits that fit in `u64` are accepted.

use std::fmt;
use std::str::FromStr;

fn parse_ascii_u64_strict(s: &str) -> Result<u64, InvalidArticleNumber> {
    let s = s.trim_matches(|c| c == ' ' || c == '\t');
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return Err(InvalidArticleNumber);
    }
    s.parse::<u64>().map_err(|_| InvalidArticleNumber)
}

/// The error for text that is not a valid Article Number or Article Count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidArticleNumber;

impl fmt::Display for InvalidArticleNumber {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("invalid number: use decimal digits that fit in 64 bits")
    }
}

impl std::error::Error for InvalidArticleNumber {}

/// A group-local article number.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ArticleNumber(pub u64);

impl ArticleNumber {
    pub fn get(self) -> u64 {
        self.0
    }
}

impl From<u64> for ArticleNumber {
    fn from(value: u64) -> Self {
        ArticleNumber(value)
    }
}

impl From<ArticleNumber> for u64 {
    fn from(value: ArticleNumber) -> Self {
        value.0
    }
}

impl FromStr for ArticleNumber {
    type Err = InvalidArticleNumber;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        parse_ascii_u64_strict(s).map(ArticleNumber)
    }
}

impl fmt::Display for ArticleNumber {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// A count of articles.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ArticleCount(pub u64);

impl ArticleCount {
    pub fn get(self) -> u64 {
        self.0
    }
}

impl From<u64> for ArticleCount {
    fn from(value: u64) -> Self {
        ArticleCount(value)
    }
}

impl From<ArticleCount> for u64 {
    fn from(value: ArticleCount) -> Self {
        value.0
    }
}

impl FromStr for ArticleCount {
    type Err = InvalidArticleNumber;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        parse_ascii_u64_strict(s).map(ArticleCount)
    }
}

impl fmt::Display for ArticleCount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_strict_decimal_numbers() {
        assert_eq!("12345".parse::<ArticleNumber>().unwrap().get(), 12345);
        assert_eq!("  12345  ".parse::<ArticleNumber>().unwrap().get(), 12345);
        assert_eq!("\t42\t".parse::<ArticleNumber>().unwrap().get(), 42);
        assert_eq!("0".parse::<ArticleNumber>().unwrap().get(), 0);
        assert_eq!(
            "18446744073709551615"
                .parse::<ArticleNumber>()
                .unwrap()
                .get(),
            u64::MAX
        );
    }

    #[test]
    fn rejects_bad_text_and_overflow() {
        for text in [
            "",
            "   ",
            "not-a-number",
            "42xyz",
            "+42",
            "-1",
            "1 2",
            "18446744073709551616",
            "99999999999999999999999999",
        ] {
            assert_eq!(
                text.parse::<ArticleNumber>(),
                Err(InvalidArticleNumber),
                "input: {text:?}"
            );
            assert_eq!(
                text.parse::<ArticleCount>(),
                Err(InvalidArticleNumber),
                "input: {text:?}"
            );
        }
    }

    #[test]
    fn counts_parse_and_format() {
        assert_eq!("7".parse::<ArticleCount>().unwrap().get(), 7);
        assert_eq!(ArticleCount(7).to_string(), "7");
        assert_eq!(ArticleNumber(9).to_string(), "9");
    }
}
