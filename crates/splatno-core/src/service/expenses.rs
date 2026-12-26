//! The travel helper: turns one approved car trip into the amount for the
//! cash-expenses line and the paragraph for the e-mail note
//! ([`crate::domain::expenses`]). Reads only; the front end puts the result
//! into the draft and saves it through `update_draft`.

use crate::db::{self, Database};
use crate::domain::expenses::{Trip, TripExpense};
use crate::domain::language::Language;
use crate::error::{Error, Issue, IssueCode, Result, check};

/// The expense for `trip` at the contact's mileage rate. Fails with
/// `Conflict("mileage_rate_missing")` when the contact has no rate set.
pub fn trip_expense(
    db: &mut Database,
    contact_id: i64,
    trip: &Trip,
    language: Language,
) -> Result<TripExpense> {
    check(trip.validate())?;
    let contact = db.read(|tx| {
        db::contacts::get(tx, contact_id)?.ok_or_else(|| Error::not_found("contact", contact_id))
    })?;
    let rate = contact
        .data
        .mileage_rate
        .ok_or(Error::Conflict("mileage_rate_missing"))?;
    trip.expense(rate, language)
        .ok_or_else(|| Error::Validation(vec![Issue::new(IssueCode::OutOfRange, "trip.km")]))
}
