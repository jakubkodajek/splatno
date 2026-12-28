//! Bank connections, downloaded movements, confirmed payments and rejected
//! suggestions.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, NaiveDate, Utc};
use rusqlite::{Connection, OptionalExtension, Row, params};
use uuid::Uuid;

use super::overview::{PAYMENT_DUE, billed};
use super::sql;
use crate::domain::actor::Actor;
use crate::domain::bank_movement::{
    BankConnection, BankMovement, BankProvider, DateGap, MatchRejection, MovementRecord,
    NewMovement, PaymentLink,
};
use crate::domain::payment_match::{MatchInvoice, MatchKind};
use crate::domain::received::BankPayments;
use crate::error::Result;
use crate::money::Amount;

// --- Connections -------------------------------------------------------------

pub fn connection(conn: &Connection, account_id: i64) -> Result<Option<BankConnection>> {
    Ok(conn
        .query_row(
            "SELECT * FROM bank_connections WHERE bank_account_id = ?1",
            params![account_id],
            connection_from_row,
        )
        .optional()?)
}

/// Every connection, by account. Accounts that were never connected are
/// missing.
pub fn connections(conn: &Connection) -> Result<Vec<BankConnection>> {
    let mut stmt = conn.prepare("SELECT * FROM bank_connections ORDER BY bank_account_id")?;
    let rows = stmt.query_map([], connection_from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Sets the provider and forgets what belonged to the previous one's token.
/// The last request and the cursor stay: the bank's waiting time does not
/// start again, and the downloaded movements stay valid.
pub fn set_provider(conn: &Connection, account_id: i64, provider: BankProvider) -> Result<()> {
    conn.execute(
        "INSERT INTO bank_connections (bank_account_id, provider, updated_at)
         VALUES (?1, ?2, ?3)
         ON CONFLICT (bank_account_id) DO UPDATE
         SET provider = excluded.provider, token_saved_at = NULL, verified_at = NULL,
             last_error = NULL, last_error_at = NULL, download_error = NULL,
             download_error_at = NULL, updated_at = excluded.updated_at",
        params![account_id, provider.as_str(), sql::now()],
    )?;
    Ok(())
}

/// Records that a token was saved, or removed (`None`). Whether the old one
/// worked says nothing about the new one, so that is forgotten; a failed
/// download is not about the token and stays.
pub fn set_token_saved(
    conn: &Connection,
    account_id: i64,
    saved_at: Option<DateTime<Utc>>,
) -> Result<()> {
    conn.execute(
        "UPDATE bank_connections
         SET token_saved_at = ?2, verified_at = NULL, last_error = NULL,
             last_error_at = NULL, updated_at = ?3
         WHERE bank_account_id = ?1",
        params![account_id, saved_at, sql::now()],
    )?;
    Ok(())
}

pub fn set_last_request(conn: &Connection, account_id: i64, at: DateTime<Utc>) -> Result<()> {
    conn.execute(
        "UPDATE bank_connections SET last_request_at = ?2, updated_at = ?3
         WHERE bank_account_id = ?1",
        params![account_id, at, sql::now()],
    )?;
    Ok(())
}

/// Moves a reservation to `at`. Returns `false`, changing nothing, if another
/// process has reserved a request since `reserved`.
pub fn renew_request(
    conn: &Connection,
    account_id: i64,
    reserved: DateTime<Utc>,
    at: DateTime<Utc>,
) -> Result<bool> {
    let renewed = conn.execute(
        "UPDATE bank_connections SET last_request_at = ?3, updated_at = ?4
         WHERE bank_account_id = ?1 AND last_request_at = ?2",
        params![account_id, reserved, at, sql::now()],
    )?;
    Ok(renewed == 1)
}

/// Puts back the time of the last request if `reserved` was never used,
/// unless another process has reserved a request since.
pub fn release_request(
    conn: &Connection,
    account_id: i64,
    reserved: DateTime<Utc>,
    previous: Option<DateTime<Utc>>,
) -> Result<()> {
    conn.execute(
        "UPDATE bank_connections SET last_request_at = ?3, updated_at = ?4
         WHERE bank_account_id = ?1 AND last_request_at = ?2",
        params![account_id, reserved, previous, sql::now()],
    )?;
    Ok(())
}

/// The bank accepted the token for this account. That brings no movements, so
/// a failed download stays.
pub fn record_verified(conn: &Connection, account_id: i64, at: DateTime<Utc>) -> Result<()> {
    conn.execute(
        "UPDATE bank_connections
         SET verified_at = ?2, last_error = NULL, last_error_at = NULL, updated_at = ?3
         WHERE bank_account_id = ?1",
        params![account_id, at, sql::now()],
    )?;
    Ok(())
}

/// The movements up to `synced_to` are stored, except those of the days in
/// `gap`. Both replace the stored values.
pub fn record_synced(
    conn: &Connection,
    account_id: i64,
    at: DateTime<Utc>,
    synced_to: NaiveDate,
    gap: Option<DateGap>,
) -> Result<()> {
    record_verified(conn, account_id, at)?;
    conn.execute(
        "UPDATE bank_connections
         SET last_success_at = ?2, synced_to = ?3, download_error = NULL,
             download_error_at = NULL
         WHERE bank_account_id = ?1",
        params![account_id, at, synced_to],
    )?;
    set_gap(conn, account_id, gap)
}

/// Moves the cursor without a download, because the stored one is wrong.
pub fn set_synced_to(conn: &Connection, account_id: i64, synced_to: NaiveDate) -> Result<()> {
    conn.execute(
        "UPDATE bank_connections SET synced_to = ?2, updated_at = ?3
         WHERE bank_account_id = ?1",
        params![account_id, synced_to, sql::now()],
    )?;
    Ok(())
}

pub fn set_gap(conn: &Connection, account_id: i64, gap: Option<DateGap>) -> Result<()> {
    conn.execute(
        "UPDATE bank_connections SET gap_from = ?2, gap_to = ?3, updated_at = ?4
         WHERE bank_account_id = ?1",
        params![
            account_id,
            gap.map(|gap| gap.from),
            gap.map(|gap| gap.to),
            sql::now()
        ],
    )?;
    Ok(())
}

/// A request failed. `code` is an error code, never a message.
pub fn record_error(
    conn: &Connection,
    account_id: i64,
    code: &str,
    at: DateTime<Utc>,
) -> Result<()> {
    conn.execute(
        "UPDATE bank_connections SET last_error = ?2, last_error_at = ?3, updated_at = ?4
         WHERE bank_account_id = ?1",
        params![account_id, code, at, sql::now()],
    )?;
    Ok(())
}

/// The bank was asked for movements and they could not be stored. This is newer
/// than any other failure, so it takes its place.
pub fn record_download_error(
    conn: &Connection,
    account_id: i64,
    code: &str,
    at: DateTime<Utc>,
) -> Result<()> {
    conn.execute(
        "UPDATE bank_connections
         SET download_error = ?2, download_error_at = ?3, last_error = NULL,
             last_error_at = NULL, updated_at = ?4
         WHERE bank_account_id = ?1",
        params![account_id, code, at, sql::now()],
    )?;
    Ok(())
}

fn connection_from_row(row: &Row<'_>) -> rusqlite::Result<BankConnection> {
    let gap: (Option<NaiveDate>, Option<NaiveDate>) = (row.get("gap_from")?, row.get("gap_to")?);
    Ok(BankConnection {
        bank_account_id: row.get("bank_account_id")?,
        provider: sql::parse(row, "provider")?,
        token_saved_at: row.get("token_saved_at")?,
        verified_at: row.get("verified_at")?,
        last_request_at: row.get("last_request_at")?,
        last_success_at: row.get("last_success_at")?,
        synced_to: row.get("synced_to")?,
        gap: match gap {
            (Some(from), Some(to)) => Some(DateGap { from, to }),
            _ => None,
        },
        last_error: row.get("last_error")?,
        last_error_at: row.get("last_error_at")?,
        download_error: row.get("download_error")?,
        download_error_at: row.get("download_error_at")?,
        updated_at: row.get("updated_at")?,
    })
}

// --- Movements -----------------------------------------------------------------

/// Finds the stored movement the bank reported under the same ID.
pub fn stored_twin(
    conn: &Connection,
    account_id: i64,
    movement: &NewMovement,
) -> Result<Option<BankMovement>> {
    let mut stmt = conn.prepare_cached(
        "SELECT * FROM bank_movements
         WHERE bank_account_id = ?1 AND provider = ?2 AND bank_ref = ?3",
    )?;
    Ok(stmt
        .query_row(
            params![account_id, movement.provider.as_str(), movement.bank_ref],
            movement_from_row,
        )
        .optional()?)
}

pub fn insert_movement(
    conn: &Connection,
    account_id: i64,
    movement: &NewMovement,
    downloaded_at: DateTime<Utc>,
) -> Result<()> {
    let mut stmt = conn.prepare_cached(
        "INSERT INTO bank_movements (bank_account_id, provider, bank_ref, order_ref, booked_on,
                                     amount_minor, currency, variable_symbol, constant_symbol,
                                     specific_symbol, counter_account, counter_bank_code,
                                     counter_name, message, user_note, payer_reference,
                                     kind_text, downloaded_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17,
                 ?18)",
    )?;
    stmt.execute(params![
        account_id,
        movement.provider.as_str(),
        movement.bank_ref,
        movement.order_ref,
        movement.booked_on,
        movement.amount.minor(),
        movement.currency,
        movement.variable_symbol,
        movement.constant_symbol,
        movement.specific_symbol,
        movement.counter_account,
        movement.counter_bank_code,
        movement.counter_name,
        movement.message,
        movement.user_note,
        movement.payer_reference,
        movement.kind_text,
        downloaded_at,
    ])?;
    Ok(())
}

/// The day of the account's newest stored movement.
pub fn newest_booking(conn: &Connection, account_id: i64) -> Result<Option<NaiveDate>> {
    Ok(conn.query_row(
        "SELECT max(booked_on) FROM bank_movements WHERE bank_account_id = ?1",
        params![account_id],
        |row| row.get(0),
    )?)
}

/// Every stored movement, newest first.
pub fn movements(conn: &Connection) -> Result<Vec<BankMovement>> {
    let mut stmt = conn.prepare("SELECT * FROM bank_movements ORDER BY booked_on DESC, id DESC")?;
    let rows = stmt.query_map([], movement_from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Every stored movement with its timestamps, by id (for exports).
pub fn movement_records(conn: &Connection) -> Result<Vec<MovementRecord>> {
    let mut stmt = conn.prepare("SELECT * FROM bank_movements ORDER BY id")?;
    let rows = stmt.query_map([], |row| {
        Ok(MovementRecord {
            movement: movement_from_row(row)?,
            downloaded_at: row.get("downloaded_at")?,
            dismissed_at: row.get("dismissed_at")?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Marks a movement as "not an invoice payment" (`Some`) or brings it back.
pub fn set_dismissed(
    conn: &Connection,
    movement_id: i64,
    dismissed_at: Option<DateTime<Utc>>,
) -> Result<()> {
    conn.execute(
        "UPDATE bank_movements SET dismissed_at = ?2 WHERE id = ?1",
        params![movement_id, dismissed_at],
    )?;
    Ok(())
}

fn movement_from_row(row: &Row<'_>) -> rusqlite::Result<BankMovement> {
    Ok(BankMovement {
        id: row.get("id")?,
        bank_account_id: row.get("bank_account_id")?,
        data: NewMovement {
            provider: sql::parse(row, "provider")?,
            bank_ref: row.get("bank_ref")?,
            order_ref: row.get("order_ref")?,
            booked_on: row.get("booked_on")?,
            amount: Amount::from_minor(row.get("amount_minor")?),
            currency: row.get("currency")?,
            variable_symbol: row.get("variable_symbol")?,
            constant_symbol: row.get("constant_symbol")?,
            specific_symbol: row.get("specific_symbol")?,
            counter_account: row.get("counter_account")?,
            counter_bank_code: row.get("counter_bank_code")?,
            counter_name: row.get("counter_name")?,
            message: row.get("message")?,
            user_note: row.get("user_note")?,
            payer_reference: row.get("payer_reference")?,
            kind_text: row.get("kind_text")?,
        },
        dismissed: row.get::<_, Option<String>>("dismissed_at")?.is_some(),
    })
}

// --- Payments and rejections -----------------------------------------------------

pub fn insert_link(
    conn: &Connection,
    movement_id: i64,
    invoice_id: Uuid,
    kind: MatchKind,
    actor: Actor,
) -> Result<()> {
    conn.execute(
        "INSERT INTO bank_payment_links (movement_id, invoice_id, match_kind, created_by,
                                         created_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            movement_id,
            invoice_id.to_string(),
            kind.as_str(),
            actor.as_str(),
            sql::now()
        ],
    )?;
    Ok(())
}

pub fn links(conn: &Connection) -> Result<Vec<PaymentLink>> {
    let mut stmt = conn.prepare("SELECT * FROM bank_payment_links ORDER BY movement_id")?;
    let rows = stmt.query_map([], |row| {
        Ok(PaymentLink {
            movement_id: row.get("movement_id")?,
            invoice_id: sql::uuid(row, "invoice_id")?,
            match_kind: sql::parse(row, "match_kind")?,
            created_by: sql::parse(row, "created_by")?,
            created_at: row.get("created_at")?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Returns `false` if the pair was already rejected.
pub fn insert_rejection(conn: &Connection, movement_id: i64, invoice_id: Uuid) -> Result<bool> {
    let inserted = conn.execute(
        "INSERT INTO bank_match_rejections (movement_id, invoice_id, created_at)
         VALUES (?1, ?2, ?3)
         ON CONFLICT (movement_id, invoice_id) DO NOTHING",
        params![movement_id, invoice_id.to_string(), sql::now()],
    )?;
    Ok(inserted == 1)
}

pub fn rejections(conn: &Connection) -> Result<Vec<MatchRejection>> {
    let mut stmt =
        conn.prepare("SELECT * FROM bank_match_rejections ORDER BY movement_id, invoice_id")?;
    let rows = stmt.query_map([], |row| {
        Ok(MatchRejection {
            movement_id: row.get("movement_id")?,
            invoice_id: sql::uuid(row, "invoice_id")?,
            created_at: row.get("created_at")?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

// --- Matching ----------------------------------------------------------------------

/// Everything the matching rules compare, read in one go. Call it inside a
/// transaction, so the parts agree with each other.
#[derive(Debug)]
pub struct MatchData {
    /// Newest first.
    pub movements: Vec<BankMovement>,
    /// Every invoice that is not a draft.
    pub invoices: Vec<MatchInvoice>,
    /// Which invoice a movement paid.
    pub paid_by: HashMap<i64, Uuid>,
    /// The keys of `paid_by`.
    pub linked: HashSet<i64>,
    pub rejected: HashSet<(i64, Uuid)>,
}

pub fn match_data(conn: &Connection) -> Result<MatchData> {
    let paid_by = paid_by(conn)?;
    let movements = movements(conn)?;
    let payments = BankPayments::new(&movements, &paid_by);
    Ok(MatchData {
        movements,
        invoices: match_invoices(conn, &payments)?,
        linked: paid_by.keys().copied().collect(),
        paid_by,
        rejected: rejections(conn)?
            .into_iter()
            .map(|r| (r.movement_id, r.invoice_id))
            .collect(),
    })
}

fn paid_by(conn: &Connection) -> Result<HashMap<i64, Uuid>> {
    Ok(links(conn)?
        .into_iter()
        .map(|link| (link.movement_id, link.invoice_id))
        .collect())
}

/// The movements linked to each invoice, for
/// [`crate::domain::received::Received`].
pub fn linked_payments(conn: &Connection) -> Result<BankPayments> {
    let paid_by = paid_by(conn)?;
    if paid_by.is_empty() {
        return Ok(BankPayments::default());
    }
    Ok(BankPayments::new(&movements(conn)?, &paid_by))
}

fn match_invoices(conn: &Connection, payments: &BankPayments) -> Result<Vec<MatchInvoice>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT id, kind, number, json_extract(customer_snapshot, '$.name') AS customer_name,
                status, variable_symbol, total_minor, currency, issue_date,
                paid_at, {PAYMENT_DUE} AS payment_due
         FROM invoices WHERE status <> 'draft'
         ORDER BY kind = 'credit_note', number"
    ))?;
    let rows = stmt.query_map([], |row| {
        let id = sql::uuid(row, "id")?;
        let billed = billed(row)?;
        let received = payments.received(id, billed);
        Ok(MatchInvoice {
            id,
            kind: billed.kind,
            number: row.get("number")?,
            customer_name: row
                .get::<_, Option<String>>("customer_name")?
                .unwrap_or_default(),
            status: billed.status,
            variable_symbol: row.get("variable_symbol")?,
            total: billed.total,
            expected: received.expected_from_bank,
            outstanding: received.outstanding,
            last_payment_on: received.last_bank_payment_on,
            currency: billed.currency,
            issue_date: row.get("issue_date")?,
            due_date: row.get("payment_due")?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}
