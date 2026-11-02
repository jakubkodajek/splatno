//! Invoice list, editor and issuing.

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use splatno_core::db::{self, invoices::InvoiceFilter};
use splatno_core::domain::actor::Actor;
use splatno_core::domain::contact::Contact;
use splatno_core::domain::invoice::{Invoice, InvoiceStatus};
use splatno_core::domain::pending::PendingAction;
use splatno_core::domain::totals::{self, Totals};
use splatno_core::error::{Error, Issue, IssueCode};
use splatno_core::money::{Amount, Currency};
use splatno_core::service;
use tauri::State;
use uuid::Uuid;

use crate::error::{CommandError, CommandResult};
use crate::forms::{DraftForm, LineForm, parse_lines};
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
    #[serde(default)]
    pub offset: u32,
}

/// One row of the invoice table.
#[derive(Debug, Serialize)]
pub struct InvoiceRow {
    pub id: Uuid,
    pub number: Option<String>,
    pub status: InvoiceStatus,
    pub overdue: bool,
    pub customer_name: String,
    pub issue_date: Option<NaiveDate>,
    pub due_date: Option<NaiveDate>,
    pub paid_at: Option<NaiveDate>,
    pub total: Amount,
    pub currency: Currency,
    pub created_by: Actor,
}

/// Rows per page; matches core's page size cap.
const PAGE_SIZE: u32 = db::invoices::MAX_PAGE_SIZE;

#[tauri::command(async, rename_all = "snake_case")]
pub fn list_invoices(
    state: State<'_, AppState>,
    filter: ListFilter,
) -> CommandResult<Vec<InvoiceRow>> {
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
        limit: PAGE_SIZE,
        offset: filter.offset,
    };
    let today = today();
    state.with_db(|db| {
        db.read(|tx| {
            let invoices = db::invoices::list(tx, &core_filter)?;
            invoices
                .into_iter()
                .map(|invoice| {
                    let customer_name = customer_name(tx, &invoice)?;
                    Ok(InvoiceRow {
                        overdue: invoice.is_overdue(today),
                        id: invoice.id,
                        number: invoice.number,
                        status: invoice.status,
                        customer_name,
                        issue_date: invoice.issue_date,
                        due_date: invoice.due_date,
                        paid_at: invoice.paid_at,
                        total: invoice.totals.total,
                        currency: invoice.currency,
                        created_by: invoice.created_by,
                    })
                })
                .collect()
        })
        .map_err(CommandError::from)
    })
}

/// The printed name for issued invoices, the current contact name for drafts.
fn customer_name(conn: &rusqlite::Connection, invoice: &Invoice) -> Result<String, Error> {
    if let Some(customer) = &invoice.customer {
        return Ok(customer.name.clone());
    }
    Ok(match invoice.contact_id {
        Some(id) => db::contacts::get(conn, id)?
            .map(|c| c.data.name)
            .unwrap_or_default(),
        None => String::new(),
    })
}

/// Everything the editor and the detail view need about one invoice.
#[derive(Debug, Serialize)]
pub struct InvoiceDetail {
    pub invoice: Invoice,
    /// The current contact (for drafts this is what will be printed).
    pub contact: Option<Contact>,
    pub requests: Vec<PendingAction>,
    pub overdue: bool,
    /// Whether lines carry a VAT rate in the VAT mode that applies on the
    /// invoice's issue date (or today for an undated draft).
    pub charges_vat: bool,
}

#[tauri::command(async, rename_all = "snake_case")]
pub fn get_invoice(state: State<'_, AppState>, id: Uuid) -> CommandResult<InvoiceDetail> {
    state.with_db(|db| Ok(load_detail(db, id)?))
}

pub(crate) fn load_detail(
    db: &mut splatno_core::Database,
    id: Uuid,
) -> Result<InvoiceDetail, Error> {
    let today = today();
    db.read(|tx| {
        let invoice = db::invoices::get(tx, id)?.ok_or_else(|| Error::NotFound {
            entity: "invoice",
            id: id.to_string(),
        })?;
        let contact = match invoice.contact_id {
            Some(contact_id) => db::contacts::get(tx, contact_id)?,
            None => None,
        };
        let mode = match &invoice.supplier {
            Some(supplier) => supplier.vat_mode,
            None => db::profile::vat_mode_on(tx, invoice.issue_date.unwrap_or(today))?,
        };
        Ok(InvoiceDetail {
            overdue: invoice.is_overdue(today),
            requests: db::pending::for_invoice(tx, id)?,
            charges_vat: mode.charges_vat(),
            contact,
            invoice,
        })
    })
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
    state.with_db(|db| Ok(service::invoices::mark_paid(db, Actor::Gui, id, paid_on)?))
}
