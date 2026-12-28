//! Obligations watchdog: an estimate of income tax, social and health
//! insurance for a year and the upcoming payment and filing deadlines. The
//! rules are in [`crate::domain::obligations`]; this module only gathers
//! the inputs. Read-only, open to every actor.

use chrono::NaiveDate;
use serde::Serialize;

use crate::db::overview as q;
use crate::db::{self, Database};
use crate::domain::obligations::calc::{self, YearEstimate};
use crate::domain::obligations::deadlines::{self, Deadline, DeadlineKind};
use crate::domain::obligations::params::params_for;
use crate::domain::obligations::{ObligationSettings, TaxRegime};
use crate::domain::profile::ExpenseRate;
use crate::error::{Error, Issue, IssueCode, Result};
use crate::money::{Amount, Currency};
use crate::service::overview::{VAT_ANNUAL_LIMIT, VAT_IMMEDIATE_LIMIT, VatTracker};

/// How far ahead the report lists deadlines.
pub const REPORT_HORIZON_DAYS: u32 = 120;
/// How far ahead alerts (start-up notification, `run-due`) look.
pub const ALERT_HORIZON_DAYS: u32 = 7;
/// Income is counted in this currency only (cash basis, like the
/// dashboard's flat-tax tracker).
const BASE_CURRENCY: Currency = Currency::Czk;

/// Everything the watchdog screen shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ObligationsReport {
    pub today: NaiveDate,
    pub year: i32,
    pub settings: ObligationSettings,
    pub expense_rate: ExpenseRate,
    /// The year whose parameters were used.
    pub params_year: i32,
    /// True when `year` has no parameters of its own and another year's
    /// were used; the figures are then rougher than usual.
    pub params_estimated: bool,
    /// CZK received on invoices in `year` ([`crate::domain::received`]).
    pub income: Amount,
    pub estimate: YearEstimate,
    /// Deadlines from `today` to `today + REPORT_HORIZON_DAYS`.
    pub deadlines: Vec<Deadline>,
    /// The entries of `deadlines` due within `alert_days`, for highlighting.
    /// Unlike [`obligation_alerts`] it does not depend on saved settings or
    /// the tax regime: the screen marks every listed deadline that is near.
    pub due_soon: Vec<Deadline>,
    /// False until the user saved obligation settings; the figures then
    /// rest on the defaults (main activity, standard regime).
    pub settings_saved: bool,
    /// `REPORT_HORIZON_DAYS`, for the screen's wording.
    pub horizon_days: u32,
    /// `ALERT_HORIZON_DAYS`, for the screen's wording.
    pub alert_days: u32,
    pub vat: VatTracker,
}

/// The estimate for `year` and the upcoming deadlines, in one read
/// transaction.
pub fn obligations(db: &mut Database, today: NaiveDate, year: i32) -> Result<ObligationsReport> {
    let (year_start, year_end) = match (
        NaiveDate::from_ymd_opt(year, 1, 1),
        NaiveDate::from_ymd_opt(year, 12, 31),
    ) {
        (Some(start), Some(end)) => (start, end),
        _ => {
            return Err(Error::Validation(vec![Issue::new(
                IssueCode::OutOfRange,
                "year",
            )]));
        }
    };
    let lookup = params_for(year);
    db.read(|tx| {
        let stored = db::obligation_settings::stored(tx)?;
        let settings_saved = stored.is_some();
        let settings = stored.unwrap_or_default();
        let expense_rate = db::profile::get(tx)?
            .map(|profile| profile.expense_rate)
            .unwrap_or_default();
        let payments = db::bank::linked_payments(tx)?;
        let ledger = q::ledger(tx, &payments, BASE_CURRENCY)?;
        let income = q::received_between(&ledger, year_start, year_end);
        let mut estimate = calc::estimate(&settings, expense_rate, income, year, lookup.params)?;
        if today <= year_end {
            estimate = estimate.for_unfinished_year();
        }
        let vat = VatTracker {
            mode: db::profile::vat_mode_on(tx, today.min(year_end))?,
            year,
            turnover: q::supplied_base_between(tx, BASE_CURRENCY, year_start, year_end)?,
            annual_limit: VAT_ANNUAL_LIMIT,
            immediate_limit: VAT_IMMEDIATE_LIMIT,
        };
        let listed = deadlines::upcoming(&settings, today, REPORT_HORIZON_DAYS);
        let soon_until = today
            .checked_add_days(chrono::Days::new(u64::from(ALERT_HORIZON_DAYS)))
            .unwrap_or(today);
        let due_soon = listed
            .iter()
            .copied()
            .filter(|d| d.date <= soon_until)
            .collect();
        Ok(ObligationsReport {
            today,
            year,
            deadlines: listed,
            due_soon,
            settings_saved,
            horizon_days: REPORT_HORIZON_DAYS,
            alert_days: ALERT_HORIZON_DAYS,
            settings,
            expense_rate,
            params_year: lookup.params.year,
            params_estimated: lookup.estimated,
            income,
            estimate,
            vat,
        })
    })
}

/// Deadlines due from `today` to `today + ALERT_HORIZON_DAYS`, for the
/// start-up notification and `splatno run-due`.
///
/// Empty until obligation settings have been saved: the defaults (main
/// activity with the health minimum) would remind a user who may owe no
/// advances at all. The flat-tax registration deadline is the last day to
/// enter or change the flat-tax regime; it stays in the report for
/// everyone but alerts only those already in the regime.
pub fn obligation_alerts(db: &Database, today: NaiveDate) -> Result<Vec<Deadline>> {
    let Some(settings) = db::obligation_settings::stored(db.conn())? else {
        return Ok(Vec::new());
    };
    let flat_tax = settings.tax_regime == TaxRegime::FlatTax;
    Ok(deadlines::upcoming(&settings, today, ALERT_HORIZON_DAYS)
        .into_iter()
        .filter(|d| flat_tax || d.kind != DeadlineKind::FlatTaxRegistration)
        .collect())
}
