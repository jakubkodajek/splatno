//! Obligations watchdog (hlídač odvodů a daní): an estimate of the income
//! tax, social insurance and health insurance of a sole trader (OSVČ) on
//! flat-rate expenses, and a calendar of the payment and filing deadlines.
//!
//! Everything here is pure: the yearly parameters ([`params`]), the
//! calculation ([`calc`]) and the deadlines ([`deadlines`]) take their inputs
//! as arguments. The figures are an estimate for planning, never a
//! replacement for the tax return or the overviews (přehledy).
//!
//! Known simplifications:
//!
//! - The settings describe the whole displayed year. A year that is partly
//!   main and partly secondary activity, or that changes the tax regime
//!   mid-year, is not modelled.
//! - Income is only what Splatno sees: CZK invoices paid in the calendar year
//!   (cash basis). Other income (employment, rent), spouse and child credits,
//!   sickness insurance and actual payments are out of scope.

pub mod calc;
pub mod deadlines;
pub mod flat_tax;
pub mod params;

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use crate::error::{Issue, IssueCode};
use crate::money::Amount;

text_enum! {
    /// Whether the trade is the person's main or secondary activity for
    /// social insurance (hlavní / vedlejší samostatná výdělečná činnost,
    /// § 9 of act 155/1995 Sb.; ČSSZ, "Definice a druhy SVČ",
    /// <https://www.cssz.gov.cz/definice-a-druhy-svc>).
    pub enum Activity {
        Main => "main",
        Secondary => "secondary",
    }
}

text_enum! {
    /// How the income tax and both insurances are paid.
    pub enum TaxRegime {
        /// Tax return plus separate social and health advances.
        Standard => "standard",
        /// Flat tax (paušální daň, § 2a of act 586/1992 Sb.): one monthly
        /// payment covers the tax and both insurances.
        FlatTax => "flat_tax",
    }
}

/// Highest amount accepted for an advance or the last tax: 10 000 000 CZK.
/// Matches the CHECK constraints in `0007_obligation_settings.sql`
/// [convention: far above any real value, catches typos in minor units].
pub const MAX_SETTINGS_AMOUNT: Amount = Amount::from_minor(1_000_000_000);
/// Earliest accepted business start [convention].
pub const MIN_STARTED_ON: NaiveDate = match NaiveDate::from_ymd_opt(1990, 1, 1) {
    Some(date) => date,
    None => NaiveDate::MIN,
};
/// Latest accepted business start [convention].
pub const MAX_STARTED_ON: NaiveDate = match NaiveDate::from_ymd_opt(2100, 12, 31) {
    Some(date) => date,
    None => NaiveDate::MAX,
};

/// What the watchdog needs to know beyond the invoices. One row in
/// `obligation_settings`; defaults until first saved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObligationSettings {
    pub activity: Activity,
    /// Whether the health-insurance minimum base applies. False for people
    /// for whom the state or an employer pays (students, pensioners,
    /// employees with at least the minimum wage, ...; VZP, "Kdo nemusí platit
    /// zálohy na pojistné").
    pub health_minimum: bool,
    pub tax_regime: TaxRegime,
    /// Flat-tax band 1..=3; used only with [`TaxRegime::FlatTax`].
    pub flat_tax_band: u8,
    /// Claims the student tax credit in years that have one.
    pub student: bool,
    /// First day of the business; prorates the first year.
    pub started_on: Option<NaiveDate>,
    /// Started with the reduced 25 % minimum social base (start year and
    /// the two following years); needs `started_on`.
    pub reduced_start: bool,
    /// Monthly social advance actually paid.
    pub social_advance: Option<Amount>,
    /// Monthly health advance actually paid.
    pub health_advance: Option<Amount>,
    /// Last known income-tax liability (decides income-tax advances).
    pub last_tax: Option<Amount>,
}

impl Default for ObligationSettings {
    fn default() -> Self {
        ObligationSettings {
            activity: Activity::Main,
            health_minimum: true,
            tax_regime: TaxRegime::Standard,
            flat_tax_band: 1,
            student: false,
            started_on: None,
            reduced_start: false,
            social_advance: None,
            health_advance: None,
            last_tax: None,
        }
    }
}

impl ObligationSettings {
    pub fn validate(&self) -> Vec<Issue> {
        let mut issues = Vec::new();
        if !(1..=3).contains(&self.flat_tax_band) {
            issues.push(Issue::new(IssueCode::OutOfRange, "flat_tax_band"));
        }
        if let Some(started_on) = self.started_on
            && !(MIN_STARTED_ON..=MAX_STARTED_ON).contains(&started_on)
        {
            issues.push(Issue::new(IssueCode::OutOfRange, "started_on"));
        }
        // The reduced start runs from the start year, so it needs the start
        // date; reported on the empty field. Mirrored by a CHECK in
        // `0007_obligation_settings.sql`.
        if self.reduced_start && self.started_on.is_none() {
            issues.push(Issue::new(IssueCode::Required, "started_on"));
        }
        for (amount, field) in [
            (self.social_advance, "social_advance"),
            (self.health_advance, "health_advance"),
            (self.last_tax, "last_tax"),
        ] {
            if let Some(amount) = amount
                && !(Amount::ZERO..=MAX_SETTINGS_AMOUNT).contains(&amount)
            {
                issues.push(Issue::new(IssueCode::OutOfRange, field));
            }
        }
        issues
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_valid() {
        assert!(ObligationSettings::default().validate().is_empty());
    }

    #[test]
    fn rejects_out_of_range_values() {
        let settings = ObligationSettings {
            flat_tax_band: 4,
            started_on: NaiveDate::from_ymd_opt(1989, 12, 31),
            social_advance: Some(Amount::from_minor(-1)),
            health_advance: Some(MAX_SETTINGS_AMOUNT),
            last_tax: Some(MAX_SETTINGS_AMOUNT + Amount::from_minor(1)),
            ..ObligationSettings::default()
        };
        let fields: Vec<_> = settings.validate().iter().map(|i| i.field).collect();
        assert_eq!(
            fields,
            ["flat_tax_band", "started_on", "social_advance", "last_tax"]
        );
    }

    #[test]
    fn reduced_start_needs_a_start_date() {
        let settings = ObligationSettings {
            reduced_start: true,
            ..ObligationSettings::default()
        };
        assert_eq!(
            settings.validate(),
            [Issue::new(IssueCode::Required, "started_on")]
        );
        let with_start = ObligationSettings {
            started_on: NaiveDate::from_ymd_opt(2027, 1, 1),
            ..settings
        };
        assert!(with_start.validate().is_empty());
    }

    #[test]
    fn band_zero_and_late_start_are_refused() {
        let settings = ObligationSettings {
            flat_tax_band: 0,
            started_on: NaiveDate::from_ymd_opt(2101, 1, 1),
            ..ObligationSettings::default()
        };
        assert_eq!(settings.validate().len(), 2);
    }
}
