//! Port of `pan/usenet-utils/numbers.{h,cc}`.
//!
//! `Numbers` stores a set of Article Numbers as sorted, disjoint, non-adjacent
//! inclusive ranges. It reads and writes the newsrc format: `1-20,100,200-300`.
//! Parsing is strict and all count math is checked.

use std::fmt;
use std::str::FromStr;

use crate::article_number::ArticleNumber;

/// An inclusive range of Article Numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    pub low: u64,
    pub high: u64,
}

impl Range {
    /// Build a range, swapping the bounds if `a > b`.
    pub fn new(a: u64, b: u64) -> Self {
        if a <= b {
            Range { low: a, high: b }
        } else {
            Range { low: b, high: a }
        }
    }

    /// True when `point` is inside `low..=high`.
    pub fn contains(&self, point: u64) -> bool {
        self.low <= point && point <= self.high
    }

    /// True when `other` is fully inside this range.
    pub fn contains_range(&self, other: &Range) -> bool {
        self.low <= other.low && other.high <= self.high
    }

    fn len(&self) -> Result<u64, NumbersError> {
        self.high
            .checked_sub(self.low)
            .and_then(|d| d.checked_add(1))
            .ok_or(NumbersError::CountOverflow)
    }
}

/// The error for a newsrc range string or a count that does not fit `u64`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumbersError {
    InvalidNumber,
    CountOverflow,
}

impl fmt::Display for NumbersError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            NumbersError::InvalidNumber => {
                "invalid range string: each token must be a number or low-high"
            }
            NumbersError::CountOverflow => "range count does not fit in 64 bits",
        };
        f.write_str(text)
    }
}

impl std::error::Error for NumbersError {}

fn trim_space_tab(s: &str) -> &str {
    s.trim_matches(|c| c == ' ' || c == '\t')
}

fn parse_bound(s: &str) -> Result<u64, NumbersError> {
    s.parse::<ArticleNumber>()
        .map(ArticleNumber::get)
        .map_err(|_| NumbersError::InvalidNumber)
}

fn parse_range_list(input: &str) -> Result<Vec<Range>, NumbersError> {
    if trim_space_tab(input).is_empty() {
        return Ok(Vec::new());
    }
    let mut ranges = Vec::new();
    for raw_token in input.split(',') {
        let token = trim_space_tab(raw_token);
        if token.is_empty() {
            return Err(NumbersError::InvalidNumber);
        }
        let range = match token.find('-') {
            Some(index) => {
                let low = parse_bound(&token[..index])?;
                let high_text = &token[index + 1..];
                if trim_space_tab(high_text).is_empty() {
                    return Err(NumbersError::InvalidNumber);
                }
                let high = parse_bound(high_text)?;
                Range::new(low, high)
            }
            None => {
                let low = parse_bound(token)?;
                Range::new(low, low)
            }
        };
        ranges.push(range);
    }
    Ok(ranges)
}

/// A set of Article Numbers, stored as sorted inclusive ranges.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Numbers {
    marked: Vec<Range>,
}

impl Numbers {
    pub fn new() -> Self {
        Numbers::default()
    }

    /// The marked ranges, sorted by `low`.
    pub fn ranges(&self) -> &[Range] {
        &self.marked
    }

    pub fn clear(&mut self) {
        self.marked.clear();
    }

    /// Add or remove `number`. Returns the previous state for `add == true`
    /// (true when it was already marked) and for `add == false` (true when it
    /// was marked and is now removed).
    pub fn mark_one(&mut self, number: u64, add: bool) -> bool {
        let changed = self
            .mark_range(number, number, add)
            .expect("one number cannot overflow a count");
        if add {
            changed == 0
        } else {
            changed != 0
        }
    }

    /// Add or remove an inclusive range `[low, high]`. Returns the count of
    /// numbers whose state changed. On error, the set is unchanged.
    pub fn mark_range(&mut self, low: u64, high: u64, add: bool) -> Result<u64, NumbersError> {
        let range = Range::new(low, high);
        if add {
            self.add_range(range)
        } else {
            self.remove_range(range)
        }
    }

    fn add_range(&mut self, range: Range) -> Result<u64, NumbersError> {
        let range_len = range.len()?;
        let mut covered: u64 = 0;
        for marked in &self.marked {
            let low = range.low.max(marked.low);
            let high = range.high.min(marked.high);
            if low <= high {
                let part = high
                    .checked_sub(low)
                    .and_then(|d| d.checked_add(1))
                    .ok_or(NumbersError::CountOverflow)?;
                covered = covered
                    .checked_add(part)
                    .ok_or(NumbersError::CountOverflow)?;
            }
        }
        let added = range_len
            .checked_sub(covered)
            .ok_or(NumbersError::CountOverflow)?;
        if added == 0 {
            return Ok(0);
        }

        self.marked.push(range);
        self.marked.sort_by_key(|r| (r.low, r.high));
        let mut merged: Vec<Range> = Vec::with_capacity(self.marked.len());
        for r in self.marked.drain(..) {
            if let Some(last) = merged.last_mut() {
                let touches = r.low <= last.high
                    || last.high.checked_add(1).is_some_and(|next| r.low == next);
                if touches {
                    if r.high > last.high {
                        last.high = r.high;
                    }
                    continue;
                }
            }
            merged.push(r);
        }
        self.marked = merged;
        Ok(added)
    }

    fn remove_range(&mut self, range: Range) -> Result<u64, NumbersError> {
        let mut removed: u64 = 0;
        let mut kept: Vec<Range> = Vec::with_capacity(self.marked.len());
        for marked in &self.marked {
            let low = range.low.max(marked.low);
            let high = range.high.min(marked.high);
            if low > high {
                kept.push(*marked);
                continue;
            }
            let part = high
                .checked_sub(low)
                .and_then(|d| d.checked_add(1))
                .ok_or(NumbersError::CountOverflow)?;
            removed = removed
                .checked_add(part)
                .ok_or(NumbersError::CountOverflow)?;
            if marked.low < range.low {
                kept.push(Range {
                    low: marked.low,
                    high: range.low - 1,
                });
            }
            if marked.high > range.high {
                kept.push(Range {
                    low: range.high + 1,
                    high: marked.high,
                });
            }
        }
        self.marked = kept;
        Ok(removed)
    }

    /// Mark or unmark a newsrc range string, such as `"1-20,100,200-300"`.
    /// On error, the set is unchanged.
    pub fn mark_str(&mut self, input: &str, add: bool) -> Result<(), NumbersError> {
        let ranges = parse_range_list(input)?;
        let mut next = self.clone();
        for range in ranges {
            next.mark_range(range.low, range.high, add)?;
        }
        *self = next;
        Ok(())
    }

    /// True when `number` is in the set.
    pub fn is_marked(&self, number: u64) -> bool {
        let index = self.marked.partition_point(|r| r.high < number);
        match self.marked.get(index) {
            Some(r) => r.contains(number),
            None => false,
        }
    }

    /// Limit the set to `low..=high`.
    pub fn clip(&mut self, low: u64, high: u64) {
        let mut kept = Vec::with_capacity(self.marked.len());
        for range in self.marked.drain(..) {
            let clipped_low = range.low.max(low);
            let clipped_high = range.high.min(high);
            if clipped_low <= clipped_high {
                kept.push(Range {
                    low: clipped_low,
                    high: clipped_high,
                });
            }
        }
        self.marked = kept;
    }
}

impl FromStr for Numbers {
    type Err = NumbersError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        let mut numbers = Numbers::new();
        numbers.mark_str(input, true)?;
        Ok(numbers)
    }
}

impl fmt::Display for Numbers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, range) in self.marked.iter().enumerate() {
            if index > 0 {
                f.write_str(",")?;
            }
            if range.low == range.high {
                write!(f, "{}", range.low)?;
            } else {
                write!(f, "{}-{}", range.low, range.high)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nums(spec: &str) -> Numbers {
        spec.parse().unwrap()
    }

    #[test]
    fn basic_mark_and_boundaries() {
        let mut n = Numbers::new();
        n.mark_str("0-1641", true).unwrap();
        assert_eq!(n.to_string(), "0-1641");
        assert_eq!(n.mark_range(0, 1586, false).unwrap(), 1587);
        assert_eq!(n.to_string(), "1587-1641");

        n.clear();
        n.mark_str("1-20,100,102,200-300", true).unwrap();
        assert!(n.is_marked(1));
        assert!(n.is_marked(19));
        assert!(n.is_marked(20));
        assert!(!n.is_marked(21));
        assert!(n.is_marked(100));
        assert!(!n.is_marked(101));
        assert!(n.is_marked(102));
    }

    #[test]
    fn mark_one_does_not_corrupt_boundaries() {
        let mut n = nums("1-20,100,102,200-300");
        assert!(!n.mark_one(101, true));
        assert!(!n.is_marked(99));
        assert!(n.is_marked(100));
        assert!(n.is_marked(101));
        assert!(n.is_marked(102));
        assert!(!n.is_marked(103));

        assert!(n.mark_one(101, false));
        assert!(!n.is_marked(99));
        assert!(n.is_marked(100));
        assert!(!n.is_marked(101));
        assert!(n.is_marked(102));
        assert!(!n.is_marked(103));
    }

    #[test]
    fn newsrc_round_trip() {
        let mut n = nums("1-20,100,102,200-300");
        assert!(n.mark_one(15, false));
        assert_eq!(n.to_string(), "1-14,16-20,100,102,200-300");
        assert!(!n.mark_one(101, true));
        assert_eq!(n.to_string(), "1-14,16-20,100-102,200-300");
        assert!(!n.mark_one(103, true));
        assert_eq!(n.to_string(), "1-14,16-20,100-103,200-300");
        assert!(!n.mark_one(105, true));
        assert_eq!(n.to_string(), "1-14,16-20,100-103,105,200-300");

        let parsed: Numbers = "1-14,16-20,100-103,105,200-300".parse().unwrap();
        assert_eq!(parsed.to_string(), "1-14,16-20,100-103,105,200-300");
    }

    #[test]
    fn mark_range_basic() {
        let mut n = nums("1-1000");
        assert_eq!(n.mark_range(100, 199, false).unwrap(), 100);
        assert_eq!(n.to_string(), "1-99,200-1000");
        assert_eq!(n.mark_range(100, 199, true).unwrap(), 100);
        assert_eq!(n.to_string(), "1-1000");

        let mut n = nums("1-500");
        assert_eq!(n.mark_range(400, 800, true).unwrap(), 300);
        assert_eq!(n.to_string(), "1-800");

        let mut n = nums("250-500");
        assert_eq!(n.mark_range(100, 400, true).unwrap(), 150);
        assert_eq!(n.to_string(), "100-500");

        let mut n = nums("250-500");
        assert_eq!(n.mark_range(100, 600, true).unwrap(), 250);
        assert_eq!(n.to_string(), "100-600");
    }

    #[test]
    fn unmark_range_basic() {
        let mut n = nums("100-500");
        assert_eq!(n.mark_range(50, 600, false).unwrap(), 401);
        assert!(n.to_string().is_empty());

        let mut n = nums("100-500");
        assert_eq!(n.mark_range(50, 200, false).unwrap(), 101);
        assert_eq!(n.to_string(), "201-500");

        let mut n = nums("100-500");
        assert_eq!(n.mark_range(400, 600, false).unwrap(), 101);
        assert_eq!(n.to_string(), "100-399");

        let mut n = nums("1-50,100-150,200-250,300-350");
        assert_eq!(n.mark_range(75, 275, false).unwrap(), 102);
        assert_eq!(n.to_string(), "1-50,300-350");

        let mut n = nums("1-50,100-150,200-250,300-350");
        assert_eq!(n.mark_range(75, 300, false).unwrap(), 103);
        assert_eq!(n.to_string(), "1-50,301-350");
    }

    #[test]
    fn unmark_outside_set_changes_nothing() {
        let mut n = nums("250-500");
        assert_eq!(n.mark_range(600, 700, false).unwrap(), 0);
        assert_eq!(n.to_string(), "250-500");
        assert_eq!(n.mark_range(50, 200, false).unwrap(), 0);
        assert_eq!(n.to_string(), "250-500");
    }

    #[test]
    fn unmark_across_gaps() {
        let mut n = nums("1-498,500-599,601-1000");
        assert_eq!(n.mark_range(500, 599, false).unwrap(), 100);
        assert_eq!(n.to_string(), "1-498,601-1000");

        let mut n = nums("1-498,500-599,601-1000");
        assert_eq!(n.mark_range(498, 601, false).unwrap(), 102);
        assert_eq!(n.to_string(), "1-497,602-1000");

        let mut n = nums("1-498,500-599,601-1000");
        assert_eq!(n.mark_range(499, 601, false).unwrap(), 101);
        assert_eq!(n.to_string(), "1-498,602-1000");
    }

    #[test]
    fn regressions() {
        // Janus Sandsgaard reported this one against 0.9.7pre5.
        let mut n = nums("17577-17578,17581-17582,17589-17590");
        assert_eq!(n.mark_range(17578, 17578, true).unwrap(), 0);
        assert_eq!(n.to_string(), "17577-17578,17581-17582,17589-17590");

        // Jiri Kubicek reported this one against 0.11.2.90.
        let mut n = Numbers::new();
        n.mark_range(1, 4, true).unwrap();
        n.mark_range(7, 9, true).unwrap();
        n.mark_range(3, 4, false).unwrap();
        assert_eq!(n.to_string(), "1-2,7-9");

        // Found during code review for 0.12.90.
        let mut n = nums("1-75, 100-120, 150-200");
        assert_eq!(n.mark_range(50, 175, true).unwrap(), 53);
        assert_eq!(n.to_string(), "1-200");

        // https://bugzilla.gnome.org/show_bug.cgi?id=77878
        let mut n = Numbers::new();
        n.mark_range(1, 4, true).unwrap();
        n.mark_range(7, 9, true).unwrap();
        n.mark_range(3, 4, false).unwrap();
        assert_eq!(n.to_string(), "1-2,7-9");
    }

    #[test]
    fn range_list_parse_and_clip() {
        let mut n = "1-20,100,102,200-300".parse::<Numbers>().unwrap();
        assert_eq!(n.to_string(), "1-20,100,102,200-300");

        n.clip(5, 250);
        assert_eq!(n.to_string(), "5-20,100,102,200-250");

        n.clip(500, 600);
        assert_eq!(n.to_string(), "");

        let n: Numbers = "".parse().unwrap();
        assert!(n.ranges().is_empty());
        let n: Numbers = "   ".parse().unwrap();
        assert!(n.ranges().is_empty());
        let n: Numbers = "20-1".parse().unwrap();
        assert_eq!(n.to_string(), "1-20");
    }

    #[test]
    fn bad_range_strings_are_rejected_and_leave_set_unchanged() {
        for spec in [
            "1,,2",
            "1,",
            ",1",
            "1-",
            "abc",
            "1-abc",
            "x-2",
            "1-2-3",
            "18446744073709551616",
            "1 2",
            "+1",
            "-1",
        ] {
            assert_eq!(
                spec.parse::<Numbers>(),
                Err(NumbersError::InvalidNumber),
                "input: {spec:?}"
            );
        }

        let mut n = nums("1-10");
        assert_eq!(
            n.mark_str("20-30,abc", true),
            Err(NumbersError::InvalidNumber)
        );
        assert_eq!(n.to_string(), "1-10");
    }

    #[test]
    fn overflow_is_an_error_and_leaves_set_unchanged() {
        let mut n = nums("5-10");
        assert_eq!(
            n.mark_range(0, u64::MAX, true),
            Err(NumbersError::CountOverflow)
        );
        assert_eq!(n.to_string(), "5-10");
        assert_eq!(
            n.mark_str("0-18446744073709551615", true),
            Err(NumbersError::CountOverflow)
        );
        assert_eq!(n.to_string(), "5-10");
    }
}
