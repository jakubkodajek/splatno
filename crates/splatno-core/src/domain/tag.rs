//! User-defined invoice tags: a name, an icon and a colour that group
//! invoices (for example by client company or project).
//!
//! Tags are bookkeeping for the user only. They are never printed, never
//! part of the approval fingerprint and never frozen: an issued invoice can
//! gain or lose a tag, because nothing the customer received changes.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::domain::text;
use crate::error::{Issue, IssueCode};

/// Longest tag name, in characters. Tags are short labels shown as chips.
pub const MAX_TAG_NAME_CHARS: usize = 40;

/// Most tags one invoice can carry (Jakub's decision, 2026-11-28: three
/// chips still fit one invoice-list row). The database enforces the same
/// limit (`invoice_tags_at_most_three` in 0005_tags.sql).
pub const MAX_TAGS_PER_INVOICE: usize = 3;

text_enum! {
    /// The tag palette. The desktop app maps each name to a background and
    /// text colour per theme (`tokens.css`, checked for contrast), so a
    /// colour is a role, not a hex value the user could make unreadable.
    pub enum TagColor {
        Gray => "gray",
        Red => "red",
        Orange => "orange",
        Amber => "amber",
        Green => "green",
        Teal => "teal",
        Blue => "blue",
        Violet => "violet",
        Pink => "pink",
    }
}

text_enum! {
    /// Icons a tag can show. The desktop app draws each with a Phosphor
    /// icon (`lib/tagIcons.ts`). The database checks only the shape of the
    /// value, so adding an icon here needs no migration.
    pub enum TagIcon {
        Tag => "tag",
        Briefcase => "briefcase",
        Buildings => "buildings",
        Storefront => "storefront",
        House => "house",
        Code => "code",
        Desktop => "desktop",
        Wrench => "wrench",
        ChartLine => "chart_line",
        Users => "users",
        Globe => "globe",
        Star => "star",
        Heart => "heart",
        Flag => "flag",
        Rocket => "rocket",
        Lightning => "lightning",
        Coffee => "coffee",
        GraduationCap => "graduation_cap",
        BookOpen => "book_open",
        Palette => "palette",
    }
}

/// A stored tag.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tag {
    pub id: i64,
    #[serde(flatten)]
    pub data: TagData,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// One invoice carrying one tag (a row of `invoice_tags`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct InvoiceTag {
    pub invoice_id: uuid::Uuid,
    pub tag_id: i64,
}

/// The editable part of a tag; used for create and update.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TagData {
    pub name: String,
    pub icon: TagIcon,
    pub color: TagColor,
}

impl TagData {
    /// Trims the name and collapses inner runs of whitespace, so "Acme  s.r.o."
    /// and "Acme s.r.o." are one tag.
    pub fn normalized(mut self) -> Self {
        self.name = self.name.split_whitespace().collect::<Vec<_>>().join(" ");
        self
    }

    /// Checks run on save. Uniqueness of the name is checked by the database
    /// (`tag_name_taken`).
    pub fn validate(&self) -> Vec<Issue> {
        let mut issues = Vec::new();
        if self.name.is_empty() {
            issues.push(Issue::new(IssueCode::Required, "tag.name"));
        } else if let Some(code) = text::check(&self.name, MAX_TAG_NAME_CHARS, false) {
            issues.push(Issue::new(code, "tag.name"));
        }
        issues
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(name: &str) -> TagData {
        TagData {
            name: name.into(),
            icon: TagIcon::Tag,
            color: TagColor::Blue,
        }
    }

    #[test]
    fn normalized_collapses_whitespace() {
        assert_eq!(data("  Acme \t s.r.o. ").normalized().name, "Acme s.r.o.");
    }

    #[test]
    fn name_is_required() {
        assert_eq!(
            data("   ").normalized().validate(),
            vec![Issue::new(IssueCode::Required, "tag.name")]
        );
    }

    #[test]
    fn name_length_is_capped_in_characters() {
        assert!(data(&"ž".repeat(40)).validate().is_empty());
        assert_eq!(
            data(&"ž".repeat(41)).validate(),
            vec![Issue::new(IssueCode::OutOfRange, "tag.name")]
        );
    }

    #[test]
    fn name_refuses_bidi_overrides() {
        assert_eq!(
            data("abc\u{202E}fed").validate(),
            vec![Issue::new(IssueCode::InvalidFormat, "tag.name")]
        );
    }

    #[test]
    fn icon_and_color_round_trip_as_text() {
        for icon in TagIcon::ALL {
            assert_eq!(icon.as_str().parse::<TagIcon>().ok(), Some(*icon));
        }
        for color in TagColor::ALL {
            assert_eq!(color.as_str().parse::<TagColor>().ok(), Some(*color));
        }
    }
}
