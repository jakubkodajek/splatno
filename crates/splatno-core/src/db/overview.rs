//! Read-only aggregate queries for the dashboard.
//!
//! Sums are in minor units of one currency. Invoices in other currencies are
//! counted separately, because Splatno does not store an exchange rate for
//! them yet (deferred from the legal review).

use chrono::NaiveDate;
use rusqlite::{Connection, Row, params};
use uuid::Uuid;

use crate::db::sql;
use crate::domain::invoice::InvoiceStatus;
use crate::domain::received::{BankPayments, Billed, Received};
use crate::error::Result;
use crate::money::{Amount, Currency};

/// Statuses that count as invoiced: issued in any payment state, not
/// cancelled and not a draft.
const ISSUED: &str = "('issued', 'partially_paid', 'paid')";
/// Statuses that still wait for money.
const OPEN: &str = "('issued', 'partially_paid')";
/// The day the payment is due, as [`crate::domain::invoice::Invoice::payment_due`]
/// computes it: the printed due date, or delivery + due days when the
/// customer counts from delivery, whichever is later. ISO dates compare as
/// text, so `max` picks the later one.
pub(super) const PAYMENT_DUE: &str = "(CASE WHEN due_from_delivery = 1 AND delivered_on IS NOT NULL
      THEN max(due_date, date(delivered_on, '+' || due_days || ' days'))
      ELSE due_date END)";

/// Sum of `total_minor` of issued invoices in `currency` with an issue date in
/// `from..=to`.
pub fn invoiced_between(
    conn: &Connection,
    currency: Currency,
    from: NaiveDate,
    to: NaiveDate,
) -> Result<Amount> {
    sum(
        conn,
        &format!(
            "SELECT COALESCE(SUM(total_minor), 0) FROM invoices
             WHERE status IN {ISSUED} AND currency = ?1
               AND issue_date BETWEEN ?2 AND ?3"
        ),
        currency,
        from,
        to,
    )
}

/// One issued invoice with what was received on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedgerEntry {
    pub invoice: Billed,
    /// The day the payment is due (see `PAYMENT_DUE`).
    pub payment_due: Option<NaiveDate>,
    pub received: Received,
}

/// Every issued invoice in `currency` (no drafts, cancelled ones or credit
/// notes). Received and owed money is summed from it, because a sum in SQL
/// could not tell which bank payments were reversed.
pub fn ledger(conn: &Connection, currency: Currency) -> Result<Vec<LedgerEntry>> {
    let payments = super::bank::linked_payments(conn)?;
    let mut stmt = conn.prepare(&format!(
        "SELECT id, kind, status, total_minor, currency, paid_at,
                {PAYMENT_DUE} AS payment_due
         FROM invoices
         WHERE status IN {ISSUED} AND kind = 'invoice' AND currency = ?1"
    ))?;
    let rows = stmt.query_map(params![currency.as_str()], |row| {
        let invoice = billed(row)?;
        Ok(LedgerEntry {
            invoice,
            payment_due: row.get("payment_due")?,
            received: payments.received(sql::uuid(row, "id")?, invoice),
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Reads the columns `kind`, `status`, `total_minor`, `currency` and
/// `paid_at`.
pub(super) fn billed(row: &Row<'_>) -> rusqlite::Result<Billed> {
    Ok(Billed {
        kind: sql::parse(row, "kind")?,
        status: sql::parse(row, "status")?,
        total: Amount::from_minor(row.get("total_minor")?),
        currency: sql::parse(row, "currency")?,
        paid_at: row.get("paid_at")?,
    })
}

/// Money received in `from..=to` (cash basis: the day it arrived, not the
/// issue date).
pub fn received_between(ledger: &[LedgerEntry], from: NaiveDate, to: NaiveDate) -> Amount {
    ledger
        .iter()
        .map(|entry| entry.received.between(from, to))
        .sum()
}

/// Sum of the VAT base (`total_base_minor`) of issued invoices in `currency`
/// with a taxable supply date in `from..=to`.
pub fn supplied_base_between(
    conn: &Connection,
    currency: Currency,
    from: NaiveDate,
    to: NaiveDate,
) -> Result<Amount> {
    sum(
        conn,
        &format!(
            "SELECT COALESCE(SUM(total_base_minor), 0) FROM invoices
             WHERE status IN {ISSUED} AND currency = ?1
               AND taxable_supply_date BETWEEN ?2 AND ?3"
        ),
        currency,
        from,
        to,
    )
}

fn sum(
    conn: &Connection,
    query: &str,
    currency: Currency,
    from: NaiveDate,
    to: NaiveDate,
) -> Result<Amount> {
    let minor: i64 = conn.query_row(query, params![currency.as_str(), from, to], |row| {
        row.get(0)
    })?;
    Ok(Amount::from_minor(minor))
}

/// Number of issued invoices in another currency than `currency` with an
/// issue date in `from..=to`. The dashboard shows it so the totals are not
/// silently incomplete.
pub fn other_currency_count(
    conn: &Connection,
    currency: Currency,
    from: NaiveDate,
    to: NaiveDate,
) -> Result<u32> {
    Ok(conn.query_row(
        &format!(
            "SELECT COUNT(*) FROM invoices
             WHERE status IN {ISSUED} AND currency <> ?1
               AND issue_date BETWEEN ?2 AND ?3"
        ),
        params![currency.as_str(), from, to],
        |row| row.get(0),
    )?)
}

/// Money still owed and the part of it past its due date. An invoice that is
/// stored as paid is owed again after the bank took its payment back; it does
/// not count as overdue, as in [`overdue_invoices`], which goes by the status.
pub fn outstanding(ledger: &[LedgerEntry], today: NaiveDate) -> Outstanding {
    let mut sums = Outstanding {
        unpaid: Amount::ZERO,
        overdue: Amount::ZERO,
        unpaid_count: 0,
        overdue_count: 0,
    };
    for entry in ledger {
        let owed = entry.received.outstanding;
        let open = entry.invoice.status != InvoiceStatus::Paid;
        if open || owed > Amount::ZERO {
            sums.unpaid += owed;
            sums.unpaid_count += 1;
        }
        if open && entry.payment_due.is_some_and(|due| due < today) {
            sums.overdue += owed;
            sums.overdue_count += 1;
        }
    }
    sums
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct Outstanding {
    pub unpaid: Amount,
    pub overdue: Amount,
    pub unpaid_count: u32,
    pub overdue_count: u32,
}

/// One overdue invoice for the dashboard list.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct OverdueInvoice {
    pub id: Uuid,
    pub number: String,
    pub customer_name: String,
    /// The day the payment is due (see `PAYMENT_DUE`), which may be later
    /// than the printed due date.
    pub due_date: NaiveDate,
    pub total: Amount,
    /// What is still owed: less than `total` after a part payment.
    pub outstanding: Amount,
    pub currency: Currency,
}

/// The columns [`due_invoice`] reads.
const DUE_COLUMNS: &str = "id, number, json_extract(customer_snapshot, '$.name') AS customer_name,
                kind, status, total_minor, currency, paid_at";

fn due_invoice(row: &Row<'_>, payments: &BankPayments) -> rusqlite::Result<OverdueInvoice> {
    let id = sql::uuid(row, "id")?;
    let invoice = billed(row)?;
    Ok(OverdueInvoice {
        id,
        number: row.get("number")?,
        customer_name: row
            .get::<_, Option<String>>("customer_name")?
            .unwrap_or_default(),
        due_date: row.get("payment_due")?,
        total: invoice.total,
        outstanding: payments.received(id, invoice).outstanding,
        currency: invoice.currency,
    })
}

/// Overdue invoices, oldest due date first.
pub fn overdue_invoices(
    conn: &Connection,
    today: NaiveDate,
    limit: u32,
) -> Result<Vec<OverdueInvoice>> {
    let payments = super::bank::linked_payments(conn)?;
    let mut stmt = conn.prepare(&format!(
        "SELECT {DUE_COLUMNS}, {PAYMENT_DUE} AS payment_due
         FROM invoices WHERE status IN {OPEN} AND {PAYMENT_DUE} < ?1
         ORDER BY payment_due, number LIMIT ?2"
    ))?;
    let rows = stmt.query_map(params![today, limit], |row| due_invoice(row, &payments))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Open (issued or partially paid) invoices due on a day in `from..=to`,
/// earliest due date first.
pub fn open_invoices_due_between(
    conn: &Connection,
    from: NaiveDate,
    to: NaiveDate,
    limit: u32,
) -> Result<Vec<OverdueInvoice>> {
    let payments = super::bank::linked_payments(conn)?;
    let mut stmt = conn.prepare(&format!(
        "SELECT {DUE_COLUMNS}, {PAYMENT_DUE} AS payment_due
         FROM invoices WHERE status IN {OPEN} AND {PAYMENT_DUE} BETWEEN ?1 AND ?2
         ORDER BY payment_due, number LIMIT ?3"
    ))?;
    let rows = stmt.query_map(params![from, to, limit], |row| due_invoice(row, &payments))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Invoiced total per customer (by the name printed on the invoice).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ClientIncome {
    pub customer_name: String,
    pub invoiced: Amount,
    pub invoice_count: u32,
}

/// Invoiced totals per customer in `currency` for issue dates in
/// `from..=to`, largest first.
pub fn income_per_client(
    conn: &Connection,
    currency: Currency,
    from: NaiveDate,
    to: NaiveDate,
) -> Result<Vec<ClientIncome>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT json_extract(customer_snapshot, '$.name') AS customer_name,
                SUM(total_minor) AS invoiced, COUNT(*) AS invoice_count
         FROM invoices
         WHERE status IN {ISSUED} AND currency = ?1 AND issue_date BETWEEN ?2 AND ?3
         GROUP BY customer_name ORDER BY invoiced DESC, customer_name"
    ))?;
    let rows = stmt.query_map(params![currency.as_str(), from, to], |row| {
        Ok(ClientIncome {
            customer_name: row
                .get::<_, Option<String>>("customer_name")?
                .unwrap_or_default(),
            invoiced: Amount::from_minor(row.get("invoiced")?),
            invoice_count: row.get("invoice_count")?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Number of drafts.
pub fn draft_count(conn: &Connection) -> Result<u32> {
    Ok(conn.query_row(
        "SELECT COUNT(*) FROM invoices WHERE status = 'draft'",
        [],
        |row| row.get(0),
    )?)
}

/// Number of approval requests that wait for a decision.
pub fn pending_count(conn: &Connection) -> Result<u32> {
    Ok(conn.query_row(
        "SELECT COUNT(*) FROM pending_actions WHERE state = 'pending'",
        [],
        |row| row.get(0),
    )?)
}

/// A contact with a send deadline (`send_by_day` set).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendRule {
    pub contact_id: i64,
    pub contact_name: String,
    pub send_by_day: u32,
}

/// Every contact with a send deadline, by name.
pub fn send_rules(conn: &Connection) -> Result<Vec<SendRule>> {
    let mut stmt = conn.prepare(
        "SELECT id, name, send_by_day FROM contacts
         WHERE send_by_day IS NOT NULL ORDER BY name, id",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(SendRule {
            contact_id: row.get("id")?,
            contact_name: row.get("name")?,
            send_by_day: row.get("send_by_day")?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// What exists for one contact and billing window: issued invoices the
/// customer has (delivered, marked sent, or paid: nobody pays an invoice they
/// did not get), issued ones not sent yet, and drafts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PeriodInvoices {
    pub sent: u32,
    pub unsent: u32,
    pub drafts: u32,
}

/// Counts the contact's invoices issued between `from` and `to` (inclusive)
/// and all its open drafts (a draft has no issue date yet, so any draft for
/// the contact is taken as the one being prepared). Cancelled invoices do
/// not count: they bill nothing.
pub fn period_invoices(
    conn: &Connection,
    contact_id: i64,
    from: NaiveDate,
    to: NaiveDate,
) -> Result<PeriodInvoices> {
    Ok(conn.query_row(
        &format!(
            "SELECT
               COUNT(CASE WHEN status IN {ISSUED} AND issue_date BETWEEN ?2 AND ?3
                           AND (delivered_on IS NOT NULL OR sent_at IS NOT NULL
                                OR status <> 'issued') THEN 1 END),
               COUNT(CASE WHEN status = 'issued' AND issue_date BETWEEN ?2 AND ?3
                           AND delivered_on IS NULL AND sent_at IS NULL THEN 1 END),
               COUNT(CASE WHEN status = 'draft' THEN 1 END)
             FROM invoices WHERE contact_id = ?1"
        ),
        params![contact_id, from, to],
        |row| {
            Ok(PeriodInvoices {
                sent: row.get(0)?,
                unsent: row.get(1)?,
                drafts: row.get(2)?,
            })
        },
    )?)
}
