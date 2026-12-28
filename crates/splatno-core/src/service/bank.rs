//! Bank sync: connecting an account, downloading its movements, and
//! confirming which invoice a payment belongs to.
//!
//! Nothing here is open to `Actor::Mcp`, reads included: an AI client must
//! not see bank data. Deciding about a payment is for the desktop app only,
//! because a confirmed payment cannot be taken back.
//!
//! This file connects accounts; `download` asks the bank, `payments` matches
//! and confirms. The keychain and the network are never touched inside a
//! transaction: both can take long (a password prompt, a timeout) and would
//! hold the write lock.

mod download;
mod payments;

use chrono::{DateTime, Duration, NaiveDate, Utc};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use crate::bank::{BankToken, SecretError, SecretStore};
use crate::db::{self, Database};
use crate::domain::actor::Actor;
use crate::domain::bank::czech_iban;
use crate::domain::bank_movement::{BankConnection, BankProvider};
use crate::domain::invoice::InvoiceStatus;
use crate::domain::payment_match::{CheckReason, MatchKind};
use crate::domain::profile::BankAccount;
use crate::error::{Error, Result, check};
use crate::money::{Amount, Currency};
use crate::service::require_not_mcp;

pub use crate::domain::bank_movement::DateGap;
pub use download::{sync, sync_due, verify};
pub use payments::{
    assignable_invoices, confirm_payment, invoice_payments, overview, reject_match, set_dismissed,
};

/// The bank code of Fio banka; its API serves its own accounts only.
const FIO_BANK_CODE: &str = "2010";

/// Shortest time between two requests with one token. Fio allows one per 30
/// seconds (API Bankovnictví v1.9, 5.2 and ch. 8); one more second covers
/// clocks and transport.
const MIN_INTERVAL: Duration = Duration::seconds(31);

/// The current time, passed in so tests can set it.
pub type Clock<'a> = &'a dyn Fn() -> DateTime<Utc>;

/// A bank account and the state of its connection. Says whether a token is
/// stored, never anything about the token itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConnectionView {
    pub bank_account_id: i64,
    pub label: String,
    pub account_number: String,
    pub bank_code: String,
    pub currency: Currency,
    pub provider: BankProvider,
    pub token_set: bool,
    pub verified_at: Option<DateTime<Utc>>,
    pub last_success_at: Option<DateTime<Utc>>,
    /// Movements up to and including this day were downloaded.
    pub synced_to: Option<NaiveDate>,
    /// Days that can no longer be downloaded and must be checked by hand.
    /// Stays until [`clear_gap`]; later gaps widen it.
    pub gap: Option<DateGap>,
    /// The code of the newest failure that is not over yet.
    pub last_error: Option<String>,
    pub last_error_at: Option<DateTime<Utc>>,
    /// The code of a download that failed before `last_error` and has not succeeded since.
    pub earlier_error: Option<String>,
    pub earlier_error_at: Option<DateTime<Utc>>,
    /// When the bank may be asked again; `None` means now.
    pub next_request_at: Option<DateTime<Utc>>,
}

/// A stored movement the bank now reports on another day. The stored row
/// stays as it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChangedMovement {
    /// The bank's ID of the movement.
    pub bank_ref: String,
    pub stored_on: NaiveDate,
    pub reported_on: NaiveDate,
}

/// What one sync did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SyncReport {
    pub from: NaiveDate,
    pub to: NaiveDate,
    /// Movements in the bank's answer.
    pub received: u32,
    /// Of those, the ones not stored before.
    pub inserted: u32,
    /// Suggestions of this account that one click confirms.
    pub exact: u32,
    /// Suggestions of this account that need a closer look.
    pub to_check: u32,
    /// Days this sync found that can no longer be downloaded. All of them,
    /// earlier syncs included, are in [`ConnectionView::gap`].
    pub gap: Option<DateGap>,
    /// Reported by every sync whose period still covers the movement.
    pub changed: Vec<ChangedMovement>,
}

/// The outcome for one account in [`sync_due`].
#[derive(Debug)]
pub struct AccountRun {
    pub bank_account_id: i64,
    pub label: String,
    pub result: Result<SyncReport>,
}

/// A movement as the front ends show it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MovementView {
    pub id: i64,
    pub booked_on: NaiveDate,
    pub amount: Amount,
    pub currency: String,
    pub variable_symbol: Option<String>,
    /// With the bank code, `number/code`.
    pub counter_account: Option<String>,
    pub counter_name: Option<String>,
    pub message: Option<String>,
    pub user_note: Option<String>,
    pub payer_reference: Option<String>,
    pub kind_text: String,
}

/// An invoice a movement may belong to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InvoiceCandidate {
    pub invoice_id: Uuid,
    pub number: String,
    pub customer_name: String,
    pub total: Amount,
    /// The amount a payment is compared with: the part of `total` no bank
    /// payment covers yet. For an open invoice that is what is still owed.
    pub expected: Amount,
    /// What is still owed; zero for an invoice marked paid by hand.
    pub outstanding: Amount,
    /// The latest booking day of the payments linked so far, without reversed
    /// ones. Completing the total marks the invoice paid on this day or on the
    /// new payment's, whichever is later.
    pub last_payment_on: Option<NaiveDate>,
    pub currency: Currency,
    pub status: InvoiceStatus,
    pub due_date: Option<NaiveDate>,
    pub kind: MatchKind,
    /// Filled for [`MatchKind::Check`] only.
    pub reasons: Vec<CheckReason>,
}

/// What the user saw of an [`InvoiceCandidate`] when confirming it. It decides
/// what a confirmation does, and that cannot be taken back, so
/// [`confirm_payment`] refuses if any of it has changed since.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SeenMatch {
    pub kind: MatchKind,
    pub reasons: Vec<CheckReason>,
    pub status: InvoiceStatus,
    pub expected: Amount,
    pub last_payment_on: Option<NaiveDate>,
}

impl From<&InvoiceCandidate> for SeenMatch {
    fn from(candidate: &InvoiceCandidate) -> Self {
        SeenMatch {
            kind: candidate.kind,
            reasons: candidate.reasons.clone(),
            status: candidate.status,
            expected: candidate.expected,
            last_payment_on: candidate.last_payment_on,
        }
    }
}

/// A movement with the invoices it may belong to, best first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PaymentSuggestion {
    pub movement: MovementView,
    pub candidates: Vec<InvoiceCandidate>,
}

/// The invoice a variable symbol belongs to, shown as a hint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InvoiceHint {
    pub number: String,
    pub status: InvoiceStatus,
}

/// An incoming movement without a suggestion.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UnmatchedMovement {
    pub movement: MovementView,
    pub reversed: bool,
    pub vs_invoice: Option<InvoiceHint>,
}

/// A confirmed payment the bank reversed later. The invoice stays paid.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReversedPayment {
    pub invoice_id: Uuid,
    pub number: String,
    pub movement: MovementView,
}

/// Everything the payments screen shows. `unmatched` and `dismissed` are
/// newest first, at most 200 each.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BankOverview {
    pub connected: bool,
    pub suggestions: Vec<PaymentSuggestion>,
    pub unmatched: Vec<UnmatchedMovement>,
    pub dismissed: Vec<MovementView>,
    pub reversed_payments: Vec<ReversedPayment>,
}

/// A confirmed payment of an invoice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LinkedPayment {
    #[serde(flatten)]
    pub movement: MovementView,
    /// The bank took the money back later. The invoice stays paid.
    pub reversed: bool,
}

/// The bank payments of one invoice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InvoicePayments {
    pub linked: Vec<LinkedPayment>,
    pub suggestions: Vec<PaymentSuggestion>,
}

/// What disconnecting an account, or removing its token, could not do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct Disconnected {
    /// This computer has no working keychain, so the token was forgotten here
    /// but not deleted. The front end must say so.
    pub token_may_remain: bool,
}

/// Chooses where an account's movements come from. Leaving `fio` deletes the
/// token first. If the keychain is locked or refuses, nothing changes; if there
/// is none ([`delete_saved_token`]), the account is disconnected all the same.
pub fn set_provider(
    db: &mut Database,
    actor: Actor,
    account_id: i64,
    provider: BankProvider,
    secrets: &dyn SecretStore,
) -> Result<Disconnected> {
    require_not_mcp(actor, "set_bank_provider")?;
    let (account, old) = db.read(|tx| {
        let account = load_account(tx, account_id)?;
        check_provider(tx, &account, provider)?;
        Ok((account, db::bank::connection(tx, account_id)?))
    })?;
    if old.as_ref().map_or(BankProvider::None, |c| c.provider) == provider {
        return Ok(Disconnected::default());
    }
    let mut done = Disconnected::default();
    if let Some(old) = old.filter(|c| c.provider == BankProvider::Fio) {
        if old.token_saved_at.is_some() {
            done = delete_saved_token(&account, secrets)?;
        } else {
            // Most likely there is no entry. Try anyway; a failure changes
            // nothing the user was told.
            let _ = secrets.delete(&token_key(&account)?);
        }
    }
    db.write(|tx| {
        // Another process may have connected the same account meanwhile.
        check_provider(tx, &account, provider)?;
        db::bank::set_provider(tx, account_id, provider)?;
        audit(
            tx,
            actor,
            account_id,
            "set_provider",
            &disconnect_diff(json!({ "provider": provider }), done),
        )
    })?;
    Ok(done)
}

/// Deletes a token the database records as saved. A backup restored on a
/// computer without a keychain records one too, and such a computer must not
/// get stuck on Fio, so `keychain_unavailable` is reported in the result. A
/// locked keychain is an error: the user can unlock it and try again.
fn delete_saved_token(account: &BankAccount, secrets: &dyn SecretStore) -> Result<Disconnected> {
    match secrets.delete(&token_key(account)?) {
        Ok(()) => Ok(Disconnected::default()),
        Err(SecretError::Unavailable) => Ok(Disconnected {
            token_may_remain: true,
        }),
        Err(error @ SecretError::Locked) => Err(bank_error(error)),
    }
}

/// Notes a token left behind in the audit entry.
fn disconnect_diff(mut diff: serde_json::Value, done: Disconnected) -> serde_json::Value {
    if done.token_may_remain {
        diff["token_may_remain"] = json!(true);
    }
    diff
}

/// Stores the token in the keychain. The account must use provider `fio`. If
/// the database cannot record it, the keychain gets back what it held.
pub fn save_token(
    db: &mut Database,
    actor: Actor,
    account_id: i64,
    raw: &str,
    secrets: &dyn SecretStore,
) -> Result<()> {
    require_not_mcp(actor, "save_bank_token")?;
    let token = match BankToken::parse(raw) {
        Ok(token) => token,
        Err(issue) => return check(vec![issue]),
    };
    let (account, connection) = db.read(|tx| load_connected(tx, account_id))?;
    let key = token_key(&account)?;
    // Without a saved token in Settings, an entry is a leftover not worth
    // putting back.
    let previous = match connection.token_saved_at {
        Some(_) => secrets.get(&key).map_err(bank_error)?,
        None => None,
    };
    secrets.set(&key, &token).map_err(bank_error)?;
    let saved = db.write(|tx| {
        load_connected(tx, account_id)?;
        db::bank::set_token_saved(tx, account_id, Some(db::sql_now()))?;
        audit(tx, actor, account_id, "save_token", &json!({}))
    });
    if matches!(saved, Err(Error::Conflict("bank_not_connected"))) {
        // Disconnected while the keychain was asking: leave no token behind
        // that no setting shows.
        secrets.delete(&key).map_err(bank_error)?;
        return Err(Error::Conflict("bank_connection_changed"));
    }
    if saved.is_err() {
        // Settings still describe the previous token, or none. If it cannot be
        // put back, a missing token is better than a new one shown as verified.
        // Best effort: the first error is the one to report.
        let restored = previous.is_some_and(|old| secrets.set(&key, &old).is_ok());
        if !restored {
            let _ = secrets.delete(&key);
        }
    }
    saved
}

/// Deletes the token from the keychain and forgets it. Without a keychain it
/// is only forgotten, and the result says so.
pub fn remove_token(
    db: &mut Database,
    actor: Actor,
    account_id: i64,
    secrets: &dyn SecretStore,
) -> Result<Disconnected> {
    require_not_mcp(actor, "remove_bank_token")?;
    let account = db.read(|tx| Ok(load_connected(tx, account_id)?.0))?;
    let done = delete_saved_token(&account, secrets)?;
    db.write(|tx| {
        db::bank::set_token_saved(tx, account_id, None)?;
        audit(
            tx,
            actor,
            account_id,
            "remove_token",
            &disconnect_diff(json!({}), done),
        )
    })?;
    Ok(done)
}

/// Forgets the days that were not downloaded, after the user has checked them
/// in internet banking. `seen` is the gap the user was shown; if a sync has
/// changed it since, nothing happens (`bank_gap_changed`). Without a gap there
/// is nothing to do.
pub fn clear_gap(db: &mut Database, actor: Actor, account_id: i64, seen: DateGap) -> Result<()> {
    require_not_mcp(actor, "clear_bank_gap")?;
    db.write(|tx| {
        load_account(tx, account_id)?;
        let Some(gap) = db::bank::connection(tx, account_id)?.and_then(|c| c.gap) else {
            return Ok(());
        };
        if gap != seen {
            return Err(Error::Conflict("bank_gap_changed"));
        }
        db::bank::set_gap(tx, account_id, None)?;
        audit(
            tx,
            actor,
            account_id,
            "clear_gap",
            &json!({ "from": gap.from, "to": gap.to }),
        )
    })
}

/// Every bank account with the state of its connection now.
pub fn connections(db: &mut Database, actor: Actor) -> Result<Vec<ConnectionView>> {
    connections_at(db, actor, db::sql_now())
}

/// [`connections`] at a given time, which decides
/// [`ConnectionView::next_request_at`].
pub fn connections_at(
    db: &mut Database,
    actor: Actor,
    now: DateTime<Utc>,
) -> Result<Vec<ConnectionView>> {
    require_not_mcp(actor, "bank_connections")?;
    db.read(|tx| {
        db::profile::bank_accounts(tx)?
            .into_iter()
            .map(|account| {
                let connection = db::bank::connection(tx, account.id)?;
                Ok(connection_view(account, connection, now))
            })
            .collect()
    })
}

fn connection_view(
    account: BankAccount,
    connection: Option<BankConnection>,
    now: DateTime<Utc>,
) -> ConnectionView {
    let mut view = ConnectionView {
        bank_account_id: account.id,
        label: account.label,
        account_number: account.account_number,
        bank_code: account.bank_code,
        currency: account.currency,
        provider: BankProvider::None,
        token_set: false,
        verified_at: None,
        last_success_at: None,
        synced_to: None,
        gap: None,
        last_error: None,
        last_error_at: None,
        earlier_error: None,
        earlier_error_at: None,
        next_request_at: None,
    };
    if let Some(connection) = connection {
        view.provider = connection.provider;
        view.token_set = connection.token_saved_at.is_some();
        view.verified_at = connection.verified_at;
        view.last_success_at = connection.last_success_at;
        view.synced_to = connection.synced_to;
        view.gap = connection.gap;
        let download = (connection.download_error, connection.download_error_at);
        let last = (connection.last_error, connection.last_error_at);
        let (newest, earlier) = if last.0.is_some() {
            (last, download)
        } else {
            (download, last)
        };
        (view.last_error, view.last_error_at) = newest;
        (view.earlier_error, view.earlier_error_at) = earlier;
        view.next_request_at = connection
            .last_request_at
            .filter(|last| requested_within(Some(*last), now, MIN_INTERVAL))
            .map(|last| last + MIN_INTERVAL);
    }
    view
}

// --- Shared helpers ----------------------------------------------------------------

/// Whether the last request was less than `interval` ago. One in the future
/// (the clock was moved back) does not count, or it could block for years;
/// the bank's own refusal is the backstop.
fn requested_within(last: Option<DateTime<Utc>>, now: DateTime<Utc>, interval: Duration) -> bool {
    last.is_some_and(|last| {
        let elapsed = now - last;
        elapsed >= Duration::zero() && elapsed < interval
    })
}

fn load_account(conn: &Connection, id: i64) -> Result<BankAccount> {
    db::profile::bank_accounts(conn)?
        .into_iter()
        .find(|account| account.id == id)
        .ok_or_else(|| Error::not_found("bank_account", id))
}

/// The account and its connection, if the connection can ask a bank.
fn load_connected(conn: &Connection, id: i64) -> Result<(BankAccount, BankConnection)> {
    let account = load_account(conn, id)?;
    let connection =
        db::bank::connection(conn, id)?.ok_or(Error::Conflict("bank_not_connected"))?;
    match connection.provider {
        BankProvider::Fio => Ok((account, connection)),
        BankProvider::None | BankProvider::Moneta | BankProvider::Other => {
            Err(Error::Conflict("bank_not_connected"))
        }
    }
}

fn check_provider(conn: &Connection, account: &BankAccount, provider: BankProvider) -> Result<()> {
    match provider {
        BankProvider::None | BankProvider::Other => Ok(()),
        BankProvider::Moneta => Err(Error::Conflict("bank_provider_unavailable")),
        BankProvider::Fio if account.bank_code != FIO_BANK_CODE => {
            Err(Error::Conflict("bank_provider_wrong_bank"))
        }
        BankProvider::Fio => check_not_connected_twice(conn, account),
    }
}

/// One account entered twice would share a token and store every payment
/// twice.
fn check_not_connected_twice(conn: &Connection, account: &BankAccount) -> Result<()> {
    let key = token_key(account)?;
    for other in db::profile::bank_accounts(conn)? {
        if other.id == account.id || token_key(&other).ok().as_ref() != Some(&key) {
            continue;
        }
        let connection = db::bank::connection(conn, other.id)?;
        if connection.is_some_and(|c| c.provider == BankProvider::Fio) {
            return Err(Error::Conflict("bank_account_duplicate"));
        }
    }
    Ok(())
}

/// The keychain entry of an account's token. Made of the account number, not
/// the row id: a demo database has an account 1 too.
fn token_key(account: &BankAccount) -> Result<String> {
    // Accounts are checked when they are added, so there is always an IBAN.
    let iban = czech_iban(&account.account_number, &account.bank_code)
        .ok_or(Error::Conflict("bank_provider_wrong_bank"))?;
    Ok(format!("fio:{iban}:{}", account.currency))
}

/// A keychain failure as a core error.
fn bank_error(error: SecretError) -> Error {
    Error::Bank(error.into())
}

/// Audit entry of a connection. `diff` holds counts, days, flags and codes only:
/// never a name, amount, symbol or token.
fn audit(
    conn: &Connection,
    actor: Actor,
    account_id: i64,
    action: &str,
    diff: &serde_json::Value,
) -> Result<()> {
    db::audit::record(
        conn,
        actor,
        "bank_account",
        &account_id.to_string(),
        action,
        diff,
    )
}
