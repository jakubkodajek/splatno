//! Invoice list, editor and issuing.

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use splatno_core::db::{self, invoices::InvoiceFilter};
use splatno_core::domain::actor::Actor;
use splatno_core::domain::expenses::TripExpense;
use splatno_core::domain::invoice::{Invoice, InvoiceStatus};
use splatno_core::domain::language::Language;
use splatno_core::domain::totals::{self, Totals};
use splatno_core::error::{Issue, IssueCode};
use splatno_core::money::Amount;
use splatno_core::service::queries::{InvoiceDetail, InvoiceSummary};
use splatno_core::service::{self, queries};
use tauri::State;
use uuid::Uuid;

use crate::error::{CommandError, CommandResult};
use crate::forms::{DraftForm, LineForm, TripForm, parse_lines};
use crate::state::AppState;

use super::today;

/// List filter from the Invoices screen. Text search happens in the window
/// over the loaded rows.
#[derive(Debug, Deserialize)]
pub struct ListFilter {
    pub status: Option<InvoiceStatus>,
    pub contact_id: Option<i64>,
    /// Calendar year of the issue date; drafts have none and are listed
    /// only when no year is chosen.
    pub year: Option<i32>,
    /// Only invoices carrying this tag.
    pub tag_id: Option<i64>,
    #[serde(default)]
    pub offset: u32,
}

/// Rows per page; matches core's page size cap.
const PAGE_SIZE: u32 = db::invoices::MAX_PAGE_SIZE;

#[tauri::command(async, rename_all = "snake_case")]
pub fn list_invoices(
    state: State<'_, AppState>,
    filter: ListFilter,
) -> CommandResult<Vec<InvoiceSummary>> {
    let year_bounds = |year: i32| {
        (
            NaiveDate::from_ymd_opt(year, 1, 1),
            NaiveDate::from_ymd_opt(year, 12, 31),
        )
    };
    let (issued_from, issued_to) = filter.year.map(year_bounds).unwrap_or((None, None));
    let core_filter = InvoiceFilter {
        status: filter.status,
        contact_id: filter.contact_id,
        issued_from,
        issued_to,
        tag_id: filter.tag_id,
        limit: PAGE_SIZE,
        offset: filter.offset,
    };
    state.with_db(|db| Ok(queries::invoice_summaries(db, &core_filter, today())?))
}

#[tauri::command(async, rename_all = "snake_case")]
pub fn get_invoice(state: State<'_, AppState>, id: Uuid) -> CommandResult<InvoiceDetail> {
    state.with_db(|db| Ok(queries::invoice_detail(db, id, today())?))
}

#[tauri::command(async, rename_all = "snake_case")]
pub fn create_draft(state: State<'_, AppState>, form: DraftForm) -> CommandResult<Invoice> {
    let input = form.into_input()?;
    state.with_db(|db| {
        Ok(service::invoices::create_draft(
            db,
            Actor::Gui,
            input,
            today(),
        )?)
    })
}

#[tauri::command(async, rename_all = "snake_case")]
pub fn update_draft(
    state: State<'_, AppState>,
    id: Uuid,
    form: DraftForm,
) -> CommandResult<Invoice> {
    let patch = form.into_patch()?;
    state.with_db(|db| {
        Ok(service::invoices::update_draft(
            db,
            Actor::Gui,
            id,
            patch,
            today(),
        )?)
    })
}

/// Line totals and the invoice totals for the editor while the user types.
/// Computed by core, never in the window.
#[derive(Debug, Serialize)]
pub struct TotalsPreview {
    pub line_totals: Vec<Amount>,
    pub totals: Totals,
}

#[tauri::command(async, rename_all = "snake_case")]
pub fn preview_totals(lines: Vec<LineForm>) -> CommandResult<TotalsPreview> {
    let inputs = parse_lines(&lines)?;
    let out_of_range =
        || CommandError::validation(vec![Issue::new(IssueCode::OutOfRange, "lines")]);
    let built = totals::build_lines(&inputs).ok_or_else(out_of_range)?;
    let totals = totals::compute(&built).ok_or_else(out_of_range)?;
    Ok(TotalsPreview {
        line_totals: built.iter().map(|line| line.total).collect(),
        totals,
    })
}

#[tauri::command(async, rename_all = "snake_case")]
pub fn duplicate_invoice(state: State<'_, AppState>, id: Uuid) -> CommandResult<Invoice> {
    state.with_db(|db| Ok(service::invoices::duplicate(db, Actor::Gui, id, today())?))
}

#[tauri::command(async, rename_all = "snake_case")]
pub fn delete_draft(state: State<'_, AppState>, id: Uuid) -> CommandResult<()> {
    state.with_db(|db| Ok(service::invoices::delete_draft(db, Actor::Gui, id)?))
}

#[tauri::command(async, rename_all = "snake_case")]
pub fn issue_invoice(state: State<'_, AppState>, id: Uuid) -> CommandResult<Invoice> {
    state.with_db(|db| {
        Ok(service::issuing::issue_invoice(
            db,
            Actor::Gui,
            id,
            today(),
        )?)
    })
}

#[tauri::command(async, rename_all = "snake_case")]
pub fn mark_paid(
    state: State<'_, AppState>,
    id: Uuid,
    paid_on: NaiveDate,
) -> CommandResult<Invoice> {
    state.with_db(|db| {
        Ok(service::invoices::mark_paid(
            db,
            Actor::Gui,
            id,
            paid_on,
            today(),
        )?)
    })
}

/// Records the day the invoice was delivered to the customer.
#[tauri::command(async, rename_all = "snake_case")]
pub fn mark_delivered(
    state: State<'_, AppState>,
    id: Uuid,
    delivered_on: NaiveDate,
) -> CommandResult<Invoice> {
    state.with_db(|db| {
        Ok(service::invoices::mark_delivered(
            db,
            Actor::Gui,
            id,
            delivered_on,
            today(),
        )?)
    })
}

/// The amount and e-mail paragraph for one car trip, at the contact's
/// mileage rate. Nothing is saved; the editor adds both to the draft.
#[tauri::command(async, rename_all = "snake_case")]
pub fn trip_expense(
    state: State<'_, AppState>,
    contact_id: i64,
    trip: TripForm,
    language: Language,
) -> CommandResult<TripExpense> {
    let trip = trip.into_trip()?;
    state.with_db(|db| {
        Ok(service::expenses::trip_expense(
            db, contact_id, &trip, language,
        )?)
    })
}
