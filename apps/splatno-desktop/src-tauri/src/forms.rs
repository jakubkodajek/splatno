//! What the frontend sends, and how it becomes core input.
//!
//! Form fields arrive as the user typed them ("1 234,50"); this module only
//! turns text into numbers. Whether a value is allowed is decided by core
//! validation, which reports problems as `Issue`s with the same field names
//! the frontend uses.

use std::str::FromStr;

use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::Deserialize;
use splatno_core::domain::contact::ContactData;
use splatno_core::domain::expenses::Trip;
use splatno_core::domain::invoice::{DraftInput, DraftPatch, LineInput};
use splatno_core::domain::language::Language;
use splatno_core::domain::vat::VatRate;
use splatno_core::error::{Issue, IssueCode};
use splatno_core::money::{Amount, Currency};

use crate::error::{CommandError, CommandResult};

/// One invoice line as typed in the editor.
#[derive(Debug, Clone, Deserialize)]
pub struct LineForm {
    pub description: String,
    pub quantity: String,
    #[serde(default)]
    pub unit: String,
    pub unit_price: String,
    /// Percent as text, or empty for non-payers.
    #[serde(default)]
    pub vat_rate: String,
}

/// The whole editor form. Empty optional fields mean "use the default".
#[derive(Debug, Clone, Deserialize)]
pub struct DraftForm {
    pub contact_id: Option<i64>,
    pub issue_date: Option<NaiveDate>,
    pub taxable_supply_date: Option<NaiveDate>,
    pub due_days: Option<u32>,
    pub currency: Option<Currency>,
    pub language: Option<Language>,
    #[serde(default)]
    pub note: String,
    /// `None` = the contact's setting.
    #[serde(default)]
    pub due_from_delivery: Option<bool>,
    #[serde(default)]
    pub email_note: String,
    pub lines: Vec<LineForm>,
}

impl DraftForm {
    pub fn into_input(self) -> CommandResult<DraftInput> {
        Ok(DraftInput {
            lines: parse_lines(&self.lines)?,
            contact_id: self.contact_id,
            issue_date: self.issue_date,
            taxable_supply_date: self.taxable_supply_date,
            due_days: self.due_days,
            currency: self.currency,
            language: self.language,
            note: self.note,
            due_from_delivery: self.due_from_delivery,
            email_note: self.email_note,
        })
    }

    /// A patch that sets every field the form holds. Core cannot clear a
    /// date or contact once set; the editor only offers changing them.
    pub fn into_patch(self) -> CommandResult<DraftPatch> {
        Ok(DraftPatch {
            lines: Some(parse_lines(&self.lines)?),
            contact_id: self.contact_id,
            issue_date: self.issue_date,
            taxable_supply_date: self.taxable_supply_date,
            due_days: self.due_days,
            currency: self.currency,
            language: self.language,
            note: Some(self.note),
            due_from_delivery: self.due_from_delivery,
            email_note: Some(self.email_note),
        })
    }
}

/// The contact form: the contact as core stores it, with the mileage rate
/// as typed ("4", "4,50"); empty means no rate.
#[derive(Debug, Clone, Deserialize)]
pub struct ContactForm {
    #[serde(flatten)]
    pub data: ContactData,
    #[serde(default)]
    pub mileage_rate_input: String,
}

impl ContactForm {
    pub fn into_data(self) -> CommandResult<ContactData> {
        let mut data = self.data;
        data.mileage_rate = match self.mileage_rate_input.trim() {
            "" => None,
            text => Some(
                parse_decimal(text)
                    .and_then(Amount::from_decimal_exact)
                    .ok_or_else(|| {
                        CommandError::validation(vec![Issue::new(
                            IssueCode::InvalidFormat,
                            "contact.mileage_rate",
                        )])
                    })?,
            ),
        };
        Ok(data)
    }
}

/// One car trip as typed in the travel helper.
#[derive(Debug, Clone, Deserialize)]
pub struct TripForm {
    pub date: Option<NaiveDate>,
    #[serde(default)]
    pub route: String,
    #[serde(default)]
    pub purpose: String,
    pub km: String,
    #[serde(default)]
    pub approved_by: String,
    #[serde(default)]
    pub notes: String,
}

impl TripForm {
    pub fn into_trip(self) -> CommandResult<Trip> {
        let km = parse_decimal(&self.km).ok_or_else(|| {
            CommandError::validation(vec![Issue::new(IssueCode::InvalidFormat, "trip.km")])
        })?;
        Ok(Trip {
            date: self.date,
            route: self.route,
            purpose: self.purpose,
            km,
            approved_by: self.approved_by,
            notes: self.notes,
        })
    }
}

/// Parses every line and reports all bad numbers at once.
pub fn parse_lines(forms: &[LineForm]) -> CommandResult<Vec<LineInput>> {
    let mut issues = Vec::new();
    let mut lines = Vec::with_capacity(forms.len());
    for (index, form) in forms.iter().enumerate() {
        let quantity = parse_decimal(&form.quantity);
        let unit_price = parse_decimal(&form.unit_price).and_then(Amount::from_decimal_exact);
        let vat_rate = match form.vat_rate.trim() {
            "" => Some(None),
            text => parse_decimal(text).and_then(VatRate::new).map(Some),
        };
        if quantity.is_none() {
            issues.push(Issue::on_line(
                IssueCode::InvalidFormat,
                "lines.quantity",
                index,
            ));
        }
        if unit_price.is_none() {
            issues.push(Issue::on_line(
                IssueCode::InvalidFormat,
                "lines.unit_price",
                index,
            ));
        }
        if vat_rate.is_none() {
            issues.push(Issue::on_line(
                IssueCode::InvalidFormat,
                "lines.vat_rate",
                index,
            ));
        }
        if let (Some(quantity), Some(unit_price), Some(vat_rate)) = (quantity, unit_price, vat_rate)
        {
            lines.push(LineInput {
                description: form.description.clone(),
                quantity,
                unit: form.unit.clone(),
                unit_price,
                vat_rate,
            });
        }
    }
    if issues.is_empty() {
        Ok(lines)
    } else {
        Err(CommandError::validation(issues))
    }
}

/// Reads a number written the Czech way or the English way: "1 234,5",
/// "1234.5", with ordinary or non-breaking spaces as thousands separators.
pub fn parse_decimal(text: &str) -> Option<Decimal> {
    let cleaned: String = text
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '\u{a0}' && *c != '\u{202f}')
        .map(|c| if c == ',' { '.' } else { c })
        .collect();
    if cleaned.is_empty() {
        return None;
    }
    Decimal::from_str(&cleaned).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(quantity: &str, price: &str, vat: &str) -> LineForm {
        LineForm {
            description: "Vývoj".into(),
            quantity: quantity.into(),
            unit: "h".into(),
            unit_price: price.into(),
            vat_rate: vat.into(),
        }
    }

    #[test]
    fn mileage_rate_is_parsed_from_text() {
        let form: ContactForm = serde_json::from_value(serde_json::json!({
            "name": "Klient",
            "ico": null,
            "dic": null,
            "address": { "street": "", "city": "", "postal_code": "", "country": "CZ" },
            "email": null,
            "default_due_days": null,
            "language": "cs",
            "ares_snapshot": null,
            "ares_fetched_at": null,
            "due_from_delivery": true,
            "send_by_day": 5,
            "mileage_rate": null,
            "mileage_rate_input": "4,50",
        }))
        .expect("form");
        let data = form.into_data().expect("valid");
        assert_eq!(data.mileage_rate, Some(Amount::from_minor(450)));
        assert!(data.due_from_delivery);
        assert_eq!(data.send_by_day, Some(5));
    }

    #[test]
    fn decimals_in_czech_and_english_notation() {
        assert_eq!(parse_decimal("1 234,50"), Decimal::from_str("1234.50").ok());
        assert_eq!(
            parse_decimal("1\u{a0}234.5"),
            Decimal::from_str("1234.5").ok()
        );
        assert_eq!(parse_decimal(" 7 "), Some(Decimal::from(7)));
        assert_eq!(parse_decimal(""), None);
        assert_eq!(parse_decimal("12abc"), None);
        assert_eq!(parse_decimal("1,2,3"), None);
    }

    #[test]
    fn lines_parse_with_and_without_vat() {
        let lines = parse_lines(&[line("10", "800", ""), line("1,5", "333,33", "21")])
            .expect("valid lines");
        assert_eq!(lines[0].unit_price, Amount::from_minor(80_000));
        assert_eq!(lines[0].vat_rate, None);
        assert_eq!(
            lines[1].quantity,
            Decimal::from_str("1.5").unwrap_or_default()
        );
        assert_eq!(
            lines[1].vat_rate.map(VatRate::percent),
            Some(Decimal::from(21))
        );
    }

    #[test]
    fn every_bad_field_is_reported_with_its_line() {
        let error = parse_lines(&[line("x", "1.234", "120"), line("1", "", "")])
            .expect_err("invalid lines");
        let found: Vec<_> = error.issues.iter().map(|i| (i.field, i.line)).collect();
        assert_eq!(
            found,
            [
                ("lines.quantity", Some(0)),
                ("lines.unit_price", Some(0)),
                ("lines.vat_rate", Some(0)),
                ("lines.unit_price", Some(1)),
            ]
        );
    }
}
