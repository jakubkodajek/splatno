//! Cash expenses (hotové výdaje) re-invoiced to a customer, and the travel
//! report that goes with car travel.
//!
//! Many companies ask contractors to bill reimbursed costs (travel,
//! accommodation, training) as one line called "Hotové výdaje" and to put
//! the details into the e-mail, not onto the invoice; car travel is paid at
//! a per-km rate the company sets. Splatno keeps the line on the invoice and
//! the details in the invoice's e-mail note, which is never printed. Neither
//! the label nor the report fields are legal requirements; they follow the
//! usual Czech travel-report headings [no source — common convention].
//!
//! The amount billed depends on the VAT mode, but that needs no code here: a
//! non-payer bills the receipt's full amount (it cannot claim the VAT), a
//! payer bills the base with the receipt's VAT rate on the line.

use chrono::{Datelike, NaiveDate};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::domain::language::Language;
use crate::domain::text;
use crate::error::{Issue, IssueCode};
use crate::money::{self, Amount};

/// The line description for re-invoiced cash expenses.
pub fn cash_expenses_label(language: Language) -> &'static str {
    match language {
        Language::Czech => "Hotové výdaje",
        Language::English => "Out-of-pocket expenses",
    }
}

/// One approved car trip, as typed in the travel helper.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Trip {
    pub date: Option<NaiveDate>,
    /// Where from and where to.
    pub route: String,
    pub purpose: String,
    pub km: Decimal,
    /// Who approved the trip.
    pub approved_by: String,
    pub notes: String,
}

/// The amount for a trip and the paragraph for the e-mail note.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TripExpense {
    /// Description of the line the amount belongs on.
    pub line_description: &'static str,
    pub amount: Amount,
    pub email_block: String,
}

impl Trip {
    pub fn validate(&self) -> Vec<Issue> {
        let mut issues = Vec::new();
        if self.date.is_none() {
            issues.push(Issue::new(IssueCode::Required, "trip.date"));
        }
        if self.km <= Decimal::ZERO {
            issues.push(Issue::new(IssueCode::OutOfRange, "trip.km"));
        }
        for (value, field) in [
            (&self.route, "trip.route"),
            (&self.purpose, "trip.purpose"),
            (&self.approved_by, "trip.approved_by"),
        ] {
            if let Some(code) = text::check(value, text::MAX_NAME_CHARS, false) {
                issues.push(Issue::new(code, field));
            }
        }
        if let Some(code) = text::check(&self.notes, text::MAX_SHORT_CHARS, true) {
            issues.push(Issue::new(code, "trip.notes"));
        }
        issues
    }

    /// `km × rate`, rounded like a line total, and the report paragraph.
    /// `None` if the amount does not fit.
    pub fn expense(&self, rate: Amount, language: Language) -> Option<TripExpense> {
        let amount = money::line_total(self.km, rate)?;
        if !amount.is_within_limit() {
            return None;
        }
        Some(TripExpense {
            line_description: cash_expenses_label(language),
            amount,
            email_block: self.email_block(language),
        })
    }

    fn email_block(&self, language: Language) -> String {
        // Formatted here rather than in `output::format`, which sits above
        // the domain layer; the result matches what that module prints.
        let date = self
            .date
            .map(|d| match language {
                Language::Czech => format!("{}. {}. {}", d.day(), d.month(), d.year()),
                Language::English => d.format("%-d %b %Y").to_string(),
            })
            .unwrap_or_default();
        let km = match language {
            Language::Czech => self.km.normalize().to_string().replace('.', ","),
            Language::English => self.km.normalize().to_string(),
        };
        let labels = match language {
            Language::Czech => [
                "Datum cesty",
                "Místo cesty",
                "Účel cesty",
                "Počet ujetých km",
                "Kým bylo schváleno",
                "Případné poznámky",
            ],
            Language::English => [
                "Date of travel",
                "Route",
                "Purpose",
                "Distance (km)",
                "Approved by",
                "Notes",
            ],
        };
        let values = [
            date,
            self.route.trim().to_owned(),
            self.purpose.trim().to_owned(),
            km.to_string(),
            self.approved_by.trim().to_owned(),
            self.notes.trim().to_owned(),
        ];
        labels
            .iter()
            .zip(values)
            .filter(|(_, value)| !value.is_empty())
            .map(|(label, value)| format!("{label}: {value}"))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal_macros::dec;

    fn trip() -> Trip {
        Trip {
            date: NaiveDate::from_ymd_opt(2027, 1, 12),
            route: "Brno – Praha a zpět".into(),
            purpose: "Schůzka s klientem".into(),
            km: dec!(412.5),
            approved_by: "Vedoucí týmu".into(),
            notes: String::new(),
        }
    }

    #[test]
    fn amount_is_km_times_rate_rounded() {
        let expense = trip()
            .expense(Amount::from_minor(400), Language::Czech)
            .expect("fits");
        assert_eq!(expense.amount, Amount::from_minor(165_000));
    }

    #[test]
    fn report_lists_the_filled_fields() {
        let expense = trip()
            .expense(Amount::from_minor(400), Language::Czech)
            .expect("fits");
        assert_eq!(
            expense.email_block,
            "Datum cesty: 12. 1. 2027\nMísto cesty: Brno – Praha a zpět\n\
             Účel cesty: Schůzka s klientem\nPočet ujetých km: 412,5\n\
             Kým bylo schváleno: Vedoucí týmu"
        );
    }

    #[test]
    fn needs_a_date_and_positive_km() {
        let issues = Trip::default().validate();
        assert!(issues.contains(&Issue::new(IssueCode::Required, "trip.date")));
        assert!(issues.contains(&Issue::new(IssueCode::OutOfRange, "trip.km")));
        assert!(trip().validate().is_empty());
    }
}
