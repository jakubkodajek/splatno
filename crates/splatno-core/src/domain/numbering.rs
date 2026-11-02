//! Invoice number patterns and variable symbols.
//!
//! A pattern mixes literal text with tokens:
//!
//! | Token     | Meaning                                   | Example |
//! |-----------|-------------------------------------------|---------|
//! | `{YYYY}`  | four-digit year of the issue date         | `2026`  |
//! | `{YY}`    | two-digit year                            | `26`    |
//! | `{NNNN}`  | counter, zero-padded to the number of `N` | `0042`  |
//!
//! Literals may use letters, digits, `-` and `_` (numbers end up in file
//! names, so no `/`). The counter must appear exactly once, and so must a
//! year token: the counter restarts every year, so without the year the
//! numbers of two years would collide.
//!
//! The variable symbol is the digits of the number. Czech bank symbols have
//! at most 10 digits [no source — common convention for Czech payment
//! symbols], so a pattern may not produce more than 10 digits.

use std::fmt::Write as _;

/// Maximum digits in a variable symbol.
pub const MAX_VARIABLE_SYMBOL_DIGITS: usize = 10;
/// Maximum width of the counter token.
const MAX_COUNTER_WIDTH: usize = 9;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Segment {
    Literal(String),
    Year4,
    Year2,
    Counter { width: usize },
}

/// Why a pattern was rejected.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PatternError {
    #[error("pattern is empty")]
    Empty,
    #[error("unknown token {{{0}}}")]
    UnknownToken(String),
    #[error("unclosed '{{'")]
    Unclosed,
    #[error("character {0:?} is not allowed")]
    InvalidChar(char),
    #[error("pattern needs exactly one counter token such as {{NNNN}}")]
    CounterCount,
    #[error(
        "pattern needs a year token, {{YYYY}} or {{YY}}, because the counter restarts every year"
    )]
    MissingYear,
    #[error("pattern produces {0} digits; a variable symbol allows at most 10")]
    TooManyDigits(usize),
}

/// A parsed, valid numbering pattern.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NumberPattern {
    segments: Vec<Segment>,
}

impl NumberPattern {
    pub fn parse(pattern: &str) -> Result<Self, PatternError> {
        if pattern.is_empty() {
            return Err(PatternError::Empty);
        }
        let mut segments = Vec::new();
        let mut chars = pattern.chars();
        let mut literal = String::new();
        while let Some(c) = chars.next() {
            if c == '{' {
                if !literal.is_empty() {
                    segments.push(Segment::Literal(std::mem::take(&mut literal)));
                }
                let mut token = String::new();
                let mut closed = false;
                for t in chars.by_ref() {
                    if t == '}' {
                        closed = true;
                        break;
                    }
                    token.push(t);
                }
                if !closed {
                    return Err(PatternError::Unclosed);
                }
                segments.push(parse_token(&token)?);
            } else if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                literal.push(c);
            } else {
                return Err(PatternError::InvalidChar(c));
            }
        }
        if !literal.is_empty() {
            segments.push(Segment::Literal(literal));
        }

        let counters = segments
            .iter()
            .filter(|s| matches!(s, Segment::Counter { .. }))
            .count();
        if counters != 1 {
            return Err(PatternError::CounterCount);
        }
        let has_year = segments
            .iter()
            .any(|s| matches!(s, Segment::Year4 | Segment::Year2));
        if !has_year {
            return Err(PatternError::MissingYear);
        }
        let parsed = NumberPattern { segments };
        let digits = parsed.digit_count();
        if digits > MAX_VARIABLE_SYMBOL_DIGITS {
            return Err(PatternError::TooManyDigits(digits));
        }
        Ok(parsed)
    }

    /// Highest counter value the pattern can show.
    pub fn max_counter(&self) -> u64 {
        let width = self
            .segments
            .iter()
            .find_map(|s| match s {
                Segment::Counter { width } => Some(*width),
                _ => None,
            })
            .unwrap_or(1);
        10u64.pow(width as u32) - 1
    }

    /// Formats the number for `year` and `counter`. Returns `None` when the
    /// counter does not fit its width (the series for the year is exhausted).
    pub fn format(&self, year: i32, counter: u64) -> Option<String> {
        if counter == 0 || counter > self.max_counter() {
            return None;
        }
        let mut out = String::new();
        for segment in &self.segments {
            // Writing to a String cannot fail.
            let _ = match segment {
                Segment::Literal(text) => write!(out, "{text}"),
                Segment::Year4 => write!(out, "{:04}", year.rem_euclid(10_000)),
                Segment::Year2 => write!(out, "{:02}", year.rem_euclid(100)),
                Segment::Counter { width } => write!(out, "{counter:0width$}"),
            };
        }
        Some(out)
    }

    /// How many digits a formatted number contains.
    fn digit_count(&self) -> usize {
        self.segments
            .iter()
            .map(|s| match s {
                Segment::Literal(text) => text.chars().filter(char::is_ascii_digit).count(),
                Segment::Year4 => 4,
                Segment::Year2 => 2,
                Segment::Counter { width } => *width,
            })
            .sum()
    }
}

fn parse_token(token: &str) -> Result<Segment, PatternError> {
    match token {
        "YYYY" => Ok(Segment::Year4),
        "YY" => Ok(Segment::Year2),
        t if !t.is_empty() && t.len() <= MAX_COUNTER_WIDTH && t.chars().all(|c| c == 'N') => {
            Ok(Segment::Counter { width: t.len() })
        }
        other => Err(PatternError::UnknownToken(other.to_owned())),
    }
}

/// The variable symbol for an invoice number: its digits, in order.
pub fn variable_symbol(number: &str) -> String {
    number.chars().filter(char::is_ascii_digit).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fmt(pattern: &str, year: i32, counter: u64) -> Option<String> {
        NumberPattern::parse(pattern).ok()?.format(year, counter)
    }

    #[test]
    fn default_pattern() {
        assert_eq!(fmt("{YYYY}{NNNN}", 2026, 1).as_deref(), Some("20260001"));
        assert_eq!(fmt("{YYYY}{NNNN}", 2026, 9999).as_deref(), Some("20269999"));
        assert_eq!(fmt("{YYYY}{NNNN}", 2026, 10_000), None);
        assert_eq!(fmt("{YYYY}{NNNN}", 2026, 0), None);
    }

    #[test]
    fn literals_and_short_year() {
        assert_eq!(fmt("FV-{YY}-{NNN}", 2026, 7).as_deref(), Some("FV-26-007"));
        assert_eq!(variable_symbol("FV-26-007"), "26007");
    }

    #[test]
    fn rejects_bad_patterns() {
        use PatternError::*;
        assert_eq!(NumberPattern::parse(""), Err(Empty));
        assert_eq!(NumberPattern::parse("{YYYY}"), Err(CounterCount));
        assert_eq!(NumberPattern::parse("{YY}{NN}{NN}"), Err(CounterCount));
        assert_eq!(NumberPattern::parse("FV{NNNN}"), Err(MissingYear));
        assert_eq!(
            NumberPattern::parse("{YYYY}{MM}{NN}"),
            Err(UnknownToken("MM".into()))
        );
        assert_eq!(NumberPattern::parse("FV/{NNNN}"), Err(InvalidChar('/')));
        assert_eq!(NumberPattern::parse("{YYYY}{NNNN"), Err(Unclosed));
        assert_eq!(
            NumberPattern::parse("{YYYY}{NNNNNNN}"),
            Err(TooManyDigits(11))
        );
        assert_eq!(
            NumberPattern::parse("1{YYYY}{NNNNNN}"),
            Err(TooManyDigits(11))
        );
    }
}
