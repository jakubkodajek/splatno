//! Which characters an invoice can print.
//!
//! The PDF uses only the fonts in `assets/fonts`, and PDF/A refuses a
//! character none of them has (an emoji, Chinese, Arabic, Hebrew). Asking the
//! fonts themselves, instead of keeping a list of ranges, means this check
//! cannot drift from what the renderer does.

use std::collections::HashSet;
use std::sync::LazyLock;

use typst::text::{FontInfo, is_default_ignorable};

/// One file per family of `output/pdf/world.rs`: the bold files have the same
/// characters. Typst falls back to the other families for a character the
/// chosen one lacks, so what counts is whether any of them has it.
const FONT_FILES: [&[u8]; 3] = [
    include_bytes!("../../assets/fonts/Inter-Regular.ttf"),
    include_bytes!("../../assets/fonts/SourceSerif4-Regular.ttf"),
    include_bytes!("../../assets/fonts/IBMPlexMono-Regular.ttf"),
];

/// The characters of each family.
static COVERAGE: LazyLock<Vec<HashSet<u32>>> = LazyLock::new(|| {
    FONT_FILES
        .iter()
        .flat_map(|file| FontInfo::iter(file))
        .map(|font| font.coverage.iter().collect())
        .collect()
});

/// Whether every character of `text` can be printed. Line breaks and tabs
/// count as printable, and so do characters that only change how their
/// neighbours look (a variation selector): Typst prints nothing for them.
pub fn is_printable(text: &str) -> bool {
    text.chars().all(|c| {
        let mut fonts = COVERAGE.iter().map(|font| font.contains(&u32::from(c)));
        match c {
            '\n' | '\r' | '\t' | '\u{2028}' | '\u{2029}' => true,
            // A combining accent is set in the font of its letter, where the
            // fallback does not help, so every family must have it.
            '\u{0300}'..='\u{036F}' => fonts.all(|has| has) || is_default_ignorable(c),
            _ => fonts.any(|has| has) || is_default_ignorable(c),
        }
    })
}
