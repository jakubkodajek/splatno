//! Checks for free text that ends up printed on invoices, and cleaning of
//! text that comes from a bank.
//!
//! Text may come from AI clients, so besides a length cap it must not hold
//! control characters or Unicode bidirectional overrides, which can make the
//! printed text read differently from what is stored ("Trojan Source",
//! CVE-2021-42574, <https://trojansource.codes/>).

use crate::domain::glyphs;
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
    let stored = check_stored(value, max_chars, multiline);
    if stored == Some(IssueCode::InvalidFormat) {
        return stored;
    }
    // Joiners (U+200C, U+200D) stay: they belong to some scripts and emoji,
    // which text that is never printed may hold.
    if value
        .chars()
        .any(|c| is_invisible(c) && !matches!(c, '\u{200C}' | '\u{200D}'))
    {
        return Some(IssueCode::UnsupportedCharacter);
    }
    stored
}

/// [`check`] for text read back from the database: what earlier versions
/// accepted must stay readable. They did not refuse zero-width characters.
pub fn check_stored(value: &str, max_chars: usize, multiline: bool) -> Option<IssueCode> {
    if value.chars().any(|c| is_forbidden(c, multiline)) {
        Some(IssueCode::InvalidFormat)
    } else if value.chars().count() > max_chars {
        Some(IssueCode::OutOfRange)
    } else {
        None
    }
}

/// [`check`] for text that is printed on the invoice: it may also hold only
/// characters the invoice fonts have.
pub fn check_printed(value: &str, max_chars: usize, multiline: bool) -> Option<IssueCode> {
    let breaks_line = !multiline && value.contains(['\u{2028}', '\u{2029}']);
    check(value, max_chars, multiline).or_else(|| {
        (breaks_line || !glyphs::is_printable(value)).then_some(IssueCode::UnsupportedCharacter)
    })
}

/// Whether a reader would see anything at all. A required name made of a
/// zero-width space or a soft hyphen is not empty, but prints as nothing.
pub fn has_visible(value: &str) -> bool {
    value.chars().any(|c| {
        !(c.is_whitespace()
            || c.is_control()
            || is_invisible(c)
            || matches!(
                c,
                '\u{00AD}' | '\u{034F}' | '\u{180E}' | '\u{FE00}'..='\u{FE0F}'
            ))
    })
}

fn is_forbidden(c: char, multiline: bool) -> bool {
    let allowed_whitespace = multiline && matches!(c, '\n' | '\r' | '\t');
    let bidi_control = matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}');
    (c.is_control() && !allowed_whitespace) || bidi_control
}

/// Cleans text from a source that cannot be asked to correct it (a bank), so
/// that the result always passes [`check`] with `max_chars`, single-line:
/// control characters and line separators become spaces, bidirectional
/// controls and zero-width characters are removed, the rest is trimmed and
/// cut to `max_chars` characters. Empty text is `None`.
pub fn sanitize(value: &str, max_chars: usize) -> Option<String> {
    let cleaned: String = value
        .chars()
        .filter(|c| !is_invisible(*c))
        .map(|c| {
            if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') {
                ' '
            } else {
                c
            }
        })
        .collect();
    let cut: String = cleaned.trim().chars().take(max_chars).collect();
    let cut = cut.trim_end();
    (!cut.is_empty()).then(|| cut.to_owned())
}

/// Characters that show nothing but can reorder or disguise the text around
/// them: bidirectional controls, zero-width characters, the byte order mark,
/// tag characters (U+E0000 block) and the supplementary variation selectors.
pub fn is_invisible(c: char) -> bool {
    matches!(
        c,
        '\u{061C}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'
            | '\u{2066}'..='\u{2069}'
            | '\u{FEFF}'
            | '\u{E0000}'..='\u{E007F}'
            | '\u{E0100}'..='\u{E01EF}'
    )
}

/// The UTF-8 text of a file the user wrote, without the byte order mark
/// some Windows editors put first (JSON does not allow one, RFC 8259,
/// section 8.1). UTF-16 is refused with a code of its own: its bytes may be
/// valid UTF-8 with a NUL after every letter, and would only fail later as
/// "bad JSON".
pub fn from_file(bytes: &[u8]) -> Result<&str, IssueCode> {
    let text = std::str::from_utf8(bytes).map_err(|_| IssueCode::NotUtf8)?;
    if text.contains('\0') {
        return Err(IssueCode::NotUtf8);
    }
    Ok(text.strip_prefix('\u{FEFF}').unwrap_or(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitized_text_always_passes_the_check() {
        for value in [
            "Příliš žluťoučký kůň",
            "a\u{0007}b\nc\u{0085}d\u{2028}e",
            "\u{FEFF}x\u{202E}y\u{2066}z\u{2069}\u{200B}\u{061C}",
            "abcd efgh",
        ] {
            let clean = sanitize(value, 5).expect("text");
            assert_eq!(check(&clean, 5, false), None, "{clean:?}");
            assert_eq!(clean, clean.trim());
        }
        assert_eq!(sanitize("a\u{0007}b\nc", 20).as_deref(), Some("a b c"));
        // The cut may end in a space.
        assert_eq!(sanitize("abcd efgh", 5).as_deref(), Some("abcd"));
        assert_eq!(sanitize(" \u{200B}\u{0000} ", 20), None);
        assert_eq!(sanitize("", 20), None);
    }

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

    /// Word processors put U+2028 between lines; every font prints it as one.
    #[test]
    fn a_line_separator_is_a_line_break() {
        let text = "první\u{2028}druhý\u{2029}třetí";
        assert_eq!(check_printed(text, MAX_LONG_CHARS, true), None);
        assert_eq!(
            check_printed(text, MAX_NAME_CHARS, false),
            Some(IssueCode::UnsupportedCharacter)
        );
    }

    #[test]
    fn stored_text_may_hold_what_new_text_may_not() {
        let text = "web\u{200B}ová adresa";
        assert_eq!(check_stored(text, MAX_NAME_CHARS, false), None);
        assert_eq!(
            check(text, MAX_NAME_CHARS, false),
            Some(IssueCode::UnsupportedCharacter)
        );
        assert_eq!(
            check_stored("abc\u{202E}fed", MAX_NAME_CHARS, false),
            Some(IssueCode::InvalidFormat)
        );
    }

    /// Tag characters and the supplementary variation selectors print
    /// nothing, and can carry a hidden message to an AI client.
    #[test]
    fn tags_and_supplementary_selectors_are_invisible() {
        for c in [
            '\u{E0000}',
            '\u{E0041}',
            '\u{E007F}',
            '\u{E0100}',
            '\u{E01EF}',
        ] {
            assert!(!has_visible(&c.to_string()), "{c:?}");
            let text = format!("Odběratel{c}");
            let refused = Some(IssueCode::UnsupportedCharacter);
            assert_eq!(check(&text, MAX_NAME_CHARS, false), refused, "{c:?}");
            assert_eq!(
                check_printed(&text, MAX_NAME_CHARS, false),
                refused,
                "{c:?}"
            );
            assert_eq!(check_stored(&text, MAX_NAME_CHARS, false), None, "{c:?}");
            assert_eq!(
                sanitize(&text, MAX_NAME_CHARS).as_deref(),
                Some("Odběratel")
            );
        }
    }

    #[test]
    fn reads_files_from_windows_editors() {
        assert_eq!(from_file("{\"a\":\"ž\"}".as_bytes()), Ok("{\"a\":\"ž\"}"));
        assert_eq!(from_file(b"\xEF\xBB\xBF{}"), Ok("{}"));
        assert_eq!(from_file(b"\xFF\xFE{\0}\0"), Err(IssueCode::NotUtf8));
        assert_eq!(from_file(b"{\0}\0"), Err(IssueCode::NotUtf8), "no BOM");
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
