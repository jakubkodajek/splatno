//! Invoices and their lines.

use chrono::NaiveDate;
use rusqlite::{Connection, OptionalExtension, Row, params};
use uuid::Uuid;

use super::sql;
use crate::domain::invoice::{Invoice, InvoiceLine, InvoiceStatus, StoredTotals};
use crate::error::{Error, Result};
use crate::money::Amount;

/// Most invoices one [`list`] call returns.
pub const MAX_PAGE_SIZE: u32 = 100;

/// Inserts a new draft row (without lines; see [`replace_lines`]).
pub fn insert_draft(conn: &Connection, invoice: &Invoice) -> Result<()> {
    conn.execute(
        "INSERT INTO invoices (id, status, kind, original_invoice_id, contact_id,
                               issue_date, taxable_supply_date, due_days, currency,
                               exchange_rate, language, note, total_base_minor,
                               total_vat_minor, total_minor, revision, created_by,
                               created_at, updated_at, due_from_delivery, email_note)
         VALUES (?1, 'draft', ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14,
                 ?15, ?16, ?17, ?18, ?19, ?20)",
        params![
            invoice.id.to_string(),
            invoice.kind.as_str(),
            invoice.original_invoice_id.map(|id| id.to_string()),
            invoice.contact_id,
            invoice.issue_date,
            invoice.taxable_supply_date,
            invoice.due_days,
            invoice.currency.as_str(),
            invoice.exchange_rate.map(|rate| rate.to_string()),
            invoice.language.as_str(),
            invoice.note,
            invoice.totals.base.minor(),
            invoice.totals.vat.minor(),
            invoice.totals.total.minor(),
            invoice.revision,
            invoice.created_by.as_str(),
            invoice.created_at,
            invoice.updated_at,
            invoice.due_from_delivery,
            invoice.email_note,
        ],
    )?;
    Ok(())
}

/// Writes the editable fields of a draft. Returns `false` if the row is not a
/// draft (any more), so the caller can report it as locked.
pub fn update_draft(conn: &Connection, invoice: &Invoice) -> Result<bool> {
    let changed = conn.execute(
        "UPDATE invoices SET contact_id = ?2, issue_date = ?3, taxable_supply_date = ?4,
                             due_days = ?5, currency = ?6, exchange_rate = ?7,
                             language = ?8, note = ?9, total_base_minor = ?10,
                             total_vat_minor = ?11, total_minor = ?12, revision = ?13,
                             updated_at = ?14, due_from_delivery = ?15, email_note = ?16
         WHERE id = ?1 AND status = 'draft'",
        params![
            invoice.id.to_string(),
            invoice.contact_id,
            invoice.issue_date,
            invoice.taxable_supply_date,
            invoice.due_days,
            invoice.currency.as_str(),
            invoice.exchange_rate.map(|rate| rate.to_string()),
            invoice.language.as_str(),
            invoice.note,
            invoice.totals.base.minor(),
            invoice.totals.vat.minor(),
            invoice.totals.total.minor(),
            invoice.revision,
            invoice.updated_at,
            invoice.due_from_delivery,
            invoice.email_note,
        ],
    )?;
    Ok(changed == 1)
}

/// Deletes all lines of a draft and inserts `lines` in their place.
pub fn replace_lines(conn: &Connection, invoice_id: Uuid, lines: &[InvoiceLine]) -> Result<()> {
    let id = invoice_id.to_string();
    conn.execute(
        "DELETE FROM invoice_lines WHERE invoice_id = ?1",
        params![id],
    )?;
    let mut stmt = conn.prepare(
        "INSERT INTO invoice_lines (invoice_id, position, description, quantity, unit,
                                    unit_price_minor, vat_rate, line_total_minor)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
    )?;
    for line in lines {
        stmt.execute(params![
            id,
            line.position,
            line.description,
            line.quantity.to_string(),
            line.unit,
            line.unit_price.minor(),
            line.vat_rate.map(|rate| rate.to_string()),
            line.total.minor(),
        ])?;
    }
    Ok(())
}

/// Turns a draft into an issued invoice: number, snapshots, dates, totals.
/// Returns `false` if the row was not a draft, and
/// `Error::Conflict("invoice_number_taken")` if the number already exists
/// (for example a sequence edited by hand in an SQLite tool).
pub fn mark_issued(conn: &Connection, invoice: &Invoice) -> Result<bool> {
    let result = conn.execute(
        "UPDATE invoices SET status = 'issued', number = ?2, supplier_snapshot = ?3,
                             customer_snapshot = ?4, issue_date = ?5,
                             taxable_supply_date = ?6, due_date = ?7, variable_symbol = ?8,
                             total_base_minor = ?9, total_vat_minor = ?10, total_minor = ?11,
                             issued_at = ?12, updated_at = ?12
         WHERE id = ?1 AND status = 'draft'",
        params![
            invoice.id.to_string(),
            invoice.number,
            invoice.supplier.as_ref().map(sql::to_json).transpose()?,
            invoice.customer.as_ref().map(sql::to_json).transpose()?,
            invoice.issue_date,
            invoice.taxable_supply_date,
            invoice.due_date,
            invoice.variable_symbol,
            invoice.totals.base.minor(),
            invoice.totals.vat.minor(),
            invoice.totals.total.minor(),
            invoice.issued_at,
        ],
    );
    match result {
        Ok(changed) => Ok(changed == 1),
        Err(error) if is_number_taken(&error) => Err(Error::Conflict("invoice_number_taken")),
        Err(error) => Err(error.into()),
    }
}

/// The number belongs to another invoice: an issued one (the trigger
/// `invoices_no_replace_number`, which SQLite runs first) or any other (the
/// UNIQUE constraint).
fn is_number_taken(error: &rusqlite::Error) -> bool {
    let rusqlite::Error::SqliteFailure(failure, Some(message)) = error else {
        return false;
    };
    match failure.extended_code {
        rusqlite::ffi::SQLITE_CONSTRAINT_TRIGGER => message.starts_with("invoice_number_taken"),
        rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE => message.contains("invoices.number"),
        _ => false,
    }
}

/// Sets an issued invoice's status to paid. Returns `false` if it was not in
/// a payable state.
pub fn mark_paid(conn: &Connection, id: Uuid, paid_on: NaiveDate) -> Result<bool> {
    let changed = conn.execute(
        "UPDATE invoices SET status = 'paid', paid_at = ?2, updated_at = ?3
         WHERE id = ?1 AND status IN ('issued', 'partially_paid')",
        params![id.to_string(), paid_on, sql::now()],
    )?;
    Ok(changed == 1)
}

/// Records that a part of an issued invoice was paid. `paid_at` stays empty: it
/// is the day the whole is paid. Returns `false` if the invoice was not in a
/// payable state.
pub fn mark_partially_paid(conn: &Connection, id: Uuid) -> Result<bool> {
    let changed = conn.execute(
        "UPDATE invoices SET status = 'partially_paid', updated_at = ?2
         WHERE id = ?1 AND status IN ('issued', 'partially_paid')",
        params![id.to_string(), sql::now()],
    )?;
    Ok(changed == 1)
}

/// Records the day an issued invoice reached the customer, and the moment it
/// was marked sent if that was not recorded yet. Returns `false` if the
/// invoice is a draft or cancelled.
pub fn mark_delivered(conn: &Connection, id: Uuid, delivered_on: NaiveDate) -> Result<bool> {
    let now = sql::now();
    let changed = conn.execute(
        "UPDATE invoices SET delivered_on = ?2, sent_at = COALESCE(sent_at, ?3), updated_at = ?3
         WHERE id = ?1 AND status IN ('issued', 'partially_paid', 'paid')",
        params![id.to_string(), delivered_on, now],
    )?;
    Ok(changed == 1)
}

/// Deletes a draft and its lines. Returns `false` if it was not a draft.
pub fn delete_draft(conn: &Connection, id: Uuid) -> Result<bool> {
    let id = id.to_string();
    conn.execute(
        "DELETE FROM invoice_lines WHERE invoice_id = ?1
           AND (SELECT status FROM invoices WHERE id = ?1) = 'draft'",
        params![id],
    )?;
    let changed = conn.execute(
        "DELETE FROM invoices WHERE id = ?1 AND status = 'draft'",
        params![id],
    )?;
    Ok(changed == 1)
}

/// One invoice with its lines.
pub fn get(conn: &Connection, id: Uuid) -> Result<Option<Invoice>> {
    let invoice = conn
        .query_row(
            "SELECT * FROM invoices WHERE id = ?1",
            params![id.to_string()],
            from_row,
        )
        .optional()?;
    with_lines(conn, invoice)
}

/// One invoice by its number, with its lines.
pub fn get_by_number(conn: &Connection, number: &str) -> Result<Option<Invoice>> {
    let invoice = conn
        .query_row(
            "SELECT * FROM invoices WHERE number = ?1",
            params![number],
            from_row,
        )
        .optional()?;
    with_lines(conn, invoice)
}

fn with_lines(conn: &Connection, invoice: Option<Invoice>) -> Result<Option<Invoice>> {
    let Some(mut invoice) = invoice else {
        return Ok(None);
    };
    invoice.lines = lines(conn, invoice.id)?;
    Ok(Some(invoice))
}

pub fn lines(conn: &Connection, invoice_id: Uuid) -> Result<Vec<InvoiceLine>> {
    let mut stmt =
        conn.prepare("SELECT * FROM invoice_lines WHERE invoice_id = ?1 ORDER BY position")?;
    let rows = stmt.query_map(params![invoice_id.to_string()], line_from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Filter for [`list`]. Unset fields do not filter.
#[derive(Debug, Clone, Default)]
pub struct InvoiceFilter {
    pub status: Option<InvoiceStatus>,
    pub contact_id: Option<i64>,
    /// Inclusive range on the issue date. Drafts without a date never match.
    pub issued_from: Option<NaiveDate>,
    pub issued_to: Option<NaiveDate>,
    /// Only invoices that carry this tag.
    pub tag_id: Option<i64>,
    /// Page size, capped at [`MAX_PAGE_SIZE`].
    pub limit: u32,
    pub offset: u32,
}

/// Invoices without lines, newest first.
pub fn list(conn: &Connection, filter: &InvoiceFilter) -> Result<Vec<Invoice>> {
    let limit = filter.limit.clamp(1, MAX_PAGE_SIZE);
    let mut stmt = conn.prepare(
        "SELECT * FROM invoices
         WHERE (?1 IS NULL OR status = ?1)
           AND (?2 IS NULL OR contact_id = ?2)
           AND (?3 IS NULL OR issue_date >= ?3)
           AND (?4 IS NULL OR issue_date <= ?4)
           AND (?7 IS NULL OR EXISTS (SELECT 1 FROM invoice_tags
                                      WHERE invoice_tags.invoice_id = invoices.id
                                        AND invoice_tags.tag_id = ?7))
         ORDER BY COALESCE(issue_date, '9999-12-31') DESC, created_at DESC
         LIMIT ?5 OFFSET ?6",
    )?;
    let rows = stmt.query_map(
        params![
            filter.status.map(|s| s.as_str()),
            filter.contact_id,
            filter.issued_from,
            filter.issued_to,
            limit,
            filter.offset,
            filter.tag_id,
        ],
        from_row,
    )?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Every invoice with its lines, oldest first (for exports). Unlike [`list`]
/// this is not paginated.
pub fn all(conn: &Connection) -> Result<Vec<Invoice>> {
    let mut stmt = conn.prepare("SELECT * FROM invoices ORDER BY created_at, id")?;
    let invoices = stmt
        .query_map([], from_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    invoices
        .into_iter()
        .map(|mut invoice| {
            invoice.lines = lines(conn, invoice.id)?;
            Ok(invoice)
        })
        .collect()
}

/// Id, number and issue date of every non-draft invoice, ordered by number.
pub fn issued_keys(conn: &Connection) -> Result<Vec<(Uuid, String, NaiveDate)>> {
    let mut stmt = conn.prepare(
        "SELECT id, number, issue_date FROM invoices WHERE status <> 'draft' ORDER BY number",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok((
            sql::uuid(row, "id")?,
            row.get("number")?,
            row.get("issue_date")?,
        ))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn from_row(row: &Row<'_>) -> rusqlite::Result<Invoice> {
    Ok(Invoice {
        id: sql::uuid(row, "id")?,
        number: row.get("number")?,
        status: sql::parse(row, "status")?,
        kind: sql::parse(row, "kind")?,
        original_invoice_id: sql::parse_opt(row, "original_invoice_id")?,
        contact_id: row.get("contact_id")?,
        supplier: sql::json_opt(row, "supplier_snapshot")?,
        customer: sql::json_opt(row, "customer_snapshot")?,
        issue_date: row.get("issue_date")?,
        taxable_supply_date: row.get("taxable_supply_date")?,
        due_days: row.get("due_days")?,
        due_date: row.get("due_date")?,
        variable_symbol: row.get("variable_symbol")?,
        currency: sql::parse(row, "currency")?,
        exchange_rate: sql::parse_opt(row, "exchange_rate")?,
        language: sql::parse(row, "language")?,
        note: row.get("note")?,
        totals: StoredTotals {
            base: Amount::from_minor(row.get("total_base_minor")?),
            vat: Amount::from_minor(row.get("total_vat_minor")?),
            total: Amount::from_minor(row.get("total_minor")?),
        },
        revision: row.get("revision")?,
        created_by: sql::parse(row, "created_by")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
        issued_at: row.get("issued_at")?,
        sent_at: row.get("sent_at")?,
        paid_at: row.get("paid_at")?,
        due_from_delivery: row.get("due_from_delivery")?,
        delivered_on: row.get("delivered_on")?,
        email_note: row.get("email_note")?,
        lines: Vec::new(),
    })
}

fn line_from_row(row: &Row<'_>) -> rusqlite::Result<InvoiceLine> {
    Ok(InvoiceLine {
        position: row.get("position")?,
        description: row.get("description")?,
        quantity: sql::decimal(row, "quantity")?,
        unit: row.get("unit")?,
        unit_price: Amount::from_minor(row.get("unit_price_minor")?),
        vat_rate: sql::parse_opt(row, "vat_rate")?,
        total: Amount::from_minor(row.get("line_total_minor")?),
    })
}
