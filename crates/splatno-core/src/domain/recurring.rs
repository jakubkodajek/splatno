//! Recurring templates (F16): a contact, lines and a monthly schedule that
//! produce **drafts** on their due dates. A template never issues anything;
//! the user reviews and issues each draft in the desktop app as usual.
//!
//! Schedule: every `interval_months` months on `day_of_month`. A day that a
//! month does not have is moved to that month's last day (31 → 30 April,
//! 28/29 February), but the next month goes back to the configured day.
//!
//! Text placeholders in the note and line descriptions are replaced when a
//! draft is created, using the occurrence date:
//!
//! | Placeholder   | Meaning                         | Example (occurrence 2026-11-01) |
//! |---------------|---------------------------------|---------------------------------|
//! | `{MM}`        | month of the occurrence         | `11`                            |
//! | `{YYYY}`      | year of the occurrence          | `2026`                          |
//! | `{PREV_MM}`   | month before the occurrence     | `10`                            |
//! | `{PREV_YYYY}` | year of the month before        | `2026`                          |
//!
//! So a template run on the 1st with the line "Vývoj software {PREV_MM}/{PREV_YYYY}"
//! bills the month that just ended.

use chrono::{DateTime, Datelike, Days, Months, NaiveDate, Utc};
use serde::{Deserialize, Serialize};

use crate::domain::actor::Actor;
use crate::domain::invoice::LineInput;
use crate::domain::language::Language;
use crate::domain::text;
use crate::error::{Issue, IssueCode};
use crate::money::Currency;

/// Longest allowed interval between two drafts.
pub const MAX_INTERVAL_MONTHS: u32 = 12;
/// Most drafts one template creates in a single `run_due` call. A computer
/// that was off for a long time catches up a year at a time instead of
/// flooding the draft list; the rest follows on the next run.
pub const MAX_CATCH_UP: usize = 12;

/// When a template produces drafts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Schedule {
    /// 1–31. Clamped to the month's last day where needed.
    pub day_of_month: u32,
    /// 1 = monthly, 3 = quarterly, 12 = yearly.
    pub interval_months: u32,
}

impl Default for Schedule {
    fn default() -> Self {
        Schedule {
            day_of_month: 1,
            interval_months: 1,
        }
    }
}

impl Schedule {
    pub fn validate(&self, issues: &mut Vec<Issue>) {
        if !(1..=31).contains(&self.day_of_month) {
            issues.push(Issue::new(IssueCode::OutOfRange, "schedule.day_of_month"));
        }
        if !(1..=MAX_INTERVAL_MONTHS).contains(&self.interval_months) {
            issues.push(Issue::new(
                IssueCode::OutOfRange,
                "schedule.interval_months",
            ));
        }
    }

    /// The occurrence in the month of `date` (year and month taken from it).
    /// `None` only for a date at the very end of chrono's range.
    pub fn occurrence_in_month(&self, date: NaiveDate) -> Option<NaiveDate> {
        let first = date.with_day(1)?;
        let last = first.checked_add_months(Months::new(1))?.pred_opt()?;
        let day = self.day_of_month.clamp(1, last.day());
        first.with_day(day)
    }

    /// The first occurrence on or after `date`, assuming the schedule may
    /// start in the month of `date`.
    pub fn first_on_or_after(&self, date: NaiveDate) -> Option<NaiveDate> {
        let this_month = self.occurrence_in_month(date)?;
        if this_month >= date {
            Some(this_month)
        } else {
            self.occurrence_in_month(date.checked_add_months(Months::new(1))?)
        }
    }

    /// The occurrence `interval_months` after `occurrence`.
    pub fn next_after(&self, occurrence: NaiveDate) -> Option<NaiveDate> {
        let month = occurrence
            .with_day(1)?
            .checked_add_months(Months::new(self.interval_months.max(1)))?;
        self.occurrence_in_month(month)
    }

    /// The first occurrence on or after `date` in the rhythm that runs
    /// through the month of `anchor` (an earlier occurrence). Used when a
    /// template is resumed or edited, so a quarterly template stays on its
    /// quarters instead of drifting to the resume month.
    pub fn next_on_or_after(&self, anchor: NaiveDate, date: NaiveDate) -> Option<NaiveDate> {
        let mut next = self.occurrence_in_month(anchor)?;
        while next < date {
            next = self.next_after(next)?;
        }
        Some(next)
    }
}

/// A stored template with its lines. Serialize only: `deny_unknown_fields`
/// on the flattened [`TemplateData`] does not combine with deserializing.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RecurringTemplate {
    pub id: i64,
    #[serde(flatten)]
    pub data: TemplateData,
    /// The next date a draft is due; `None` once `ends_on` has passed.
    pub next_run_on: Option<NaiveDate>,
    /// The latest occurrence a draft was created for.
    pub last_run_on: Option<NaiveDate>,
    pub created_by: Actor,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl RecurringTemplate {
    /// Whether `run_due` would create a draft for this template on `today`.
    pub fn is_due(&self, today: NaiveDate) -> bool {
        self.data.active && self.next_run_on.is_some_and(|next| next <= today)
    }
}

/// The editable part of a template; used for create and update.
///
/// Unknown fields are refused, so a typo in a hand-written template JSON
/// (`"due_day"`) is an error instead of a silently ignored setting.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TemplateData {
    /// Shown in the template list, never printed.
    pub name: String,
    pub contact_id: i64,
    pub schedule: Schedule,
    /// No draft before this date. Defaults to the day the template is saved.
    pub starts_on: Option<NaiveDate>,
    /// No draft after this date. `None` runs until paused or deleted.
    pub ends_on: Option<NaiveDate>,
    pub active: bool,
    /// Defaults to the contact's, then the profile's due days.
    pub due_days: Option<u32>,
    pub currency: Option<Currency>,
    /// Defaults to the contact's language.
    pub language: Option<Language>,
    /// May contain the placeholders listed in the module docs.
    pub note: String,
    pub lines: Vec<LineInput>,
}

impl TemplateData {
    pub fn normalized(mut self) -> Self {
        self.name = self.name.trim().to_owned();
        self.note = self.note.trim().to_owned();
        self
    }

    /// Template-level checks. The lines and the note are checked as a draft
    /// too (by the service, which knows the VAT mode).
    pub fn validate(&self) -> Vec<Issue> {
        let mut issues = Vec::new();
        if self.name.is_empty() {
            issues.push(Issue::new(IssueCode::Required, "template.name"));
        } else if let Some(code) = text::check(&self.name, text::MAX_NAME_CHARS, false) {
            issues.push(Issue::new(code, "template.name"));
        }
        if self.lines.is_empty() {
            issues.push(Issue::new(IssueCode::Required, "lines"));
        }
        self.schedule.validate(&mut issues);
        if let (Some(starts), Some(ends)) = (self.starts_on, self.ends_on)
            && ends < starts
        {
            issues.push(Issue::new(IssueCode::DateOrder, "template.ends_on"));
        }
        // Printed, so the same check as the note of a draft: `run_due` could
        // not create one from it.
        if let Some(code) = text::check_printed(&self.note, text::MAX_LONG_CHARS, true) {
            issues.push(Issue::new(code, "note"));
        }
        issues
    }
}

/// Replaces the placeholders listed in the module docs.
pub fn fill_placeholders(text: &str, occurrence: NaiveDate) -> String {
    let previous = occurrence
        .with_day(1)
        .and_then(|first| first.checked_sub_days(Days::new(1)))
        .unwrap_or(occurrence);
    // Longest tokens first so `{PREV_MM}` is not touched by `{MM}`.
    text.replace("{PREV_YYYY}", &format!("{:04}", previous.year()))
        .replace("{PREV_MM}", &format!("{:02}", previous.month()))
        .replace("{YYYY}", &format!("{:04}", occurrence.year()))
        .replace("{MM}", &format!("{:02}", occurrence.month()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap_or_default()
    }

    fn monthly(day: u32) -> Schedule {
        Schedule {
            day_of_month: day,
            interval_months: 1,
        }
    }

    #[test]
    fn day_is_clamped_to_month_end_and_restored() {
        let s = monthly(31);
        assert_eq!(s.next_after(date(2027, 1, 31)), Some(date(2027, 2, 28)));
        assert_eq!(s.next_after(date(2027, 2, 28)), Some(date(2027, 3, 31)));
        assert_eq!(s.next_after(date(2028, 1, 31)), Some(date(2028, 2, 29)));
        assert_eq!(s.next_after(date(2026, 3, 31)), Some(date(2026, 4, 30)));
    }

    #[test]
    fn interval_crosses_years() {
        let quarterly = Schedule {
            day_of_month: 15,
            interval_months: 3,
        };
        assert_eq!(
            quarterly.next_after(date(2026, 11, 15)),
            Some(date(2027, 2, 15))
        );
        let yearly = Schedule {
            day_of_month: 1,
            interval_months: 12,
        };
        assert_eq!(yearly.next_after(date(2026, 1, 1)), Some(date(2027, 1, 1)));
    }

    #[test]
    fn first_occurrence() {
        let s = monthly(5);
        assert_eq!(
            s.first_on_or_after(date(2026, 11, 2)),
            Some(date(2026, 11, 5))
        );
        assert_eq!(
            s.first_on_or_after(date(2026, 11, 5)),
            Some(date(2026, 11, 5))
        );
        assert_eq!(
            s.first_on_or_after(date(2026, 11, 6)),
            Some(date(2026, 12, 5))
        );
        assert_eq!(
            monthly(31).first_on_or_after(date(2027, 2, 10)),
            Some(date(2027, 2, 28))
        );
    }

    #[test]
    fn next_on_or_after_keeps_rhythm() {
        let quarterly = Schedule {
            day_of_month: 1,
            interval_months: 3,
        };
        // Anchored at January: resuming in May continues with July, not June.
        assert_eq!(
            quarterly.next_on_or_after(date(2026, 1, 1), date(2026, 5, 10)),
            Some(date(2026, 7, 1))
        );
        assert_eq!(
            quarterly.next_on_or_after(date(2026, 1, 1), date(2026, 4, 1)),
            Some(date(2026, 4, 1))
        );
    }

    #[test]
    fn placeholders() {
        assert_eq!(
            fill_placeholders(
                "Vývoj {PREV_MM}/{PREV_YYYY}, vystaveno {MM}/{YYYY}",
                date(2027, 1, 1)
            ),
            "Vývoj 12/2026, vystaveno 01/2027"
        );
        assert_eq!(fill_placeholders("{mm} {X}", date(2027, 1, 1)), "{mm} {X}");
    }

    #[test]
    fn validation() {
        let data = TemplateData {
            name: " ".into(),
            schedule: Schedule {
                day_of_month: 0,
                interval_months: 13,
            },
            starts_on: Some(date(2026, 12, 1)),
            ends_on: Some(date(2026, 11, 1)),
            note: "abc\u{202E}fed".into(),
            ..TemplateData::default()
        }
        .normalized();
        let fields: Vec<_> = data.validate().iter().map(|i| i.field).collect();
        assert_eq!(
            fields,
            [
                "template.name",
                "lines",
                "schedule.day_of_month",
                "schedule.interval_months",
                "template.ends_on",
                "note"
            ]
        );

        let typo = serde_json::from_str::<TemplateData>(r#"{"name": "x", "due_day": 14}"#);
        assert!(typo.is_err(), "unknown fields are refused");

        let multiline_name = TemplateData {
            name: "a\nb".into(),
            ..TemplateData::default()
        };
        assert_eq!(
            multiline_name.validate()[0],
            Issue::new(IssueCode::InvalidFormat, "template.name")
        );
    }
}
