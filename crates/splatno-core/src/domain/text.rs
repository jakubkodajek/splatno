//! Checks for free text that ends up printed on invoices.
//!
//! Text may come from AI clients, so besides a length cap it must not hold
//! control characters or Unicode bidirectional overrides, which can make the
//! printed text read differently from what is stored ("Trojan Source",
//! CVE-2021-42574, <https://trojansource.codes/>).

use crate::error::IssueCode;

/// Names, address parts, labels.
pub const MAX_NAME_CHARS: usize = 200;
/// Registration note, units, e-mail, phone.
pub const MAX_SHORT_CHARS: usize = 500;
/// Notes and line descriptions.
pub const MAX_LONG_CHARS: usize = 2_000;

/// Returns the issue for `value`, or `None` if it is acceptable.
/// `multiline` allows line breaks and tabs (notes, descriptions).
pub fn check(value: &str, max_chars: usize, multiline: bool) -> Option<IssueCode> {
    if value.chars().any(|c| is_forbidden(c, multiline)) {
        return Some(IssueCode::InvalidFormat);
    }
    if value.chars().count() > max_chars {
        return Some(IssueCode::OutOfRange);
    }
    None
}

fn is_forbidden(c: char, multiline: bool) -> bool {
    let allowed_whitespace = multiline && matches!(c, '\n' | '\r' | '\t');
    let bidi_control = matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}');
    (c.is_control() && !allowed_whitespace) || bidi_control
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_normal_text() {
        assert_eq!(check("Příliš žluťoučký kůň", MAX_NAME_CHARS, false), None);
        assert_eq!(check("line 1\nline 2", MAX_LONG_CHARS, true), None);
    }

    #[test]
    fn rejects_controls_and_bidi() {
        assert_eq!(
            check("a\nb", MAX_NAME_CHARS, false),
            Some(IssueCode::InvalidFormat)
        );
        assert_eq!(
            check("a\u{0007}", MAX_LONG_CHARS, true),
            Some(IssueCode::InvalidFormat)
        );
        assert_eq!(
            check("a\u{0085}", MAX_LONG_CHARS, true),
            Some(IssueCode::InvalidFormat)
        );
        assert_eq!(
            check("abc\u{202E}fed", MAX_NAME_CHARS, false),
            Some(IssueCode::InvalidFormat)
        );
        assert_eq!(
            check("x\u{2066}y", MAX_LONG_CHARS, true),
            Some(IssueCode::InvalidFormat)
        );
    }

    #[test]
    fn caps_length_in_characters() {
        assert_eq!(check(&"ž".repeat(200), MAX_NAME_CHARS, false), None);
        assert_eq!(
            check(&"ž".repeat(201), MAX_NAME_CHARS, false),
            Some(IssueCode::OutOfRange)
        );
    }
}
