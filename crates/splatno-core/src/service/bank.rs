//! Bank sync: connecting an account, downloading its movements, and
//! confirming which invoice a payment belongs to.
//!
//! Nothing here is open to `Actor::Mcp`, reads included: an AI client must
//! not see bank data. Deciding about a payment is for the desktop app only,
//! because a confirmed payment cannot be taken back.
//!
//! Contract skeleton: after the actor check every function returns
//! `Error::Conflict("bank_not_connected")`.

use chrono::{DateTime, NaiveDate, Utc};
use serde::Serialize;
use uuid::Uuid;

use crate::bank::{SecretStore, Transport};
use crate::db::Database;
use crate::domain::actor::Actor;
use crate::domain::bank_movement::BankProvider;
use crate::domain::invoice::InvoiceStatus;
use crate::domain::payment_match::{CheckReason, MatchKind};
use crate::error::{Error, Result};
use crate::money::{Amount, Currency};
use crate::service::{require_gui, require_not_mcp};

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
    /// An error code.
    pub last_error: Option<String>,
    pub last_error_at: Option<DateTime<Utc>>,
    /// When the bank may be asked again; `None` means now.
    pub next_request_at: Option<DateTime<Utc>>,
}

/// Days that no request covered, both included.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct DateGap {
    pub from: NaiveDate,
    pub to: NaiveDate,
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
    /// Days that can no longer be downloaded and must be checked by hand.
    pub gap: Option<DateGap>,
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
    pub currency: Currency,
    pub status: InvoiceStatus,
    pub due_date: Option<NaiveDate>,
    pub kind: MatchKind,
    /// Filled for [`MatchKind::Check`] only.
    pub reasons: Vec<CheckReason>,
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

/// The bank payments of one invoice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InvoicePayments {
    pub linked: Vec<MovementView>,
    pub suggestions: Vec<PaymentSuggestion>,
}

/// Chooses where an account's movements come from. Leaving `fio` deletes the
/// token first; if that fails, nothing changes.
pub fn set_provider(
    _db: &mut Database,
    actor: Actor,
    _account_id: i64,
    _provider: BankProvider,
    _secrets: &dyn SecretStore,
) -> Result<()> {
    require_not_mcp(actor, "set_provider")?;
    not_implemented()
}

/// Stores the token in the keychain. The account must use provider `fio`.
pub fn save_token(
    _db: &mut Database,
    actor: Actor,
    _account_id: i64,
    _raw: &str,
    _secrets: &dyn SecretStore,
) -> Result<()> {
    require_not_mcp(actor, "save_token")?;
    not_implemented()
}

/// Deletes the token from the keychain.
pub fn remove_token(
    _db: &mut Database,
    actor: Actor,
    _account_id: i64,
    _secrets: &dyn SecretStore,
) -> Result<()> {
    require_not_mcp(actor, "remove_token")?;
    not_implemented()
}

/// Asks the bank for today's movements to check that the token works and
/// belongs to this account. Stores no movement, but uses up the 30 seconds.
pub fn verify(
    _db: &mut Database,
    actor: Actor,
    _account_id: i64,
    _secrets: &dyn SecretStore,
    _transport: &dyn Transport,
    _clock: Clock<'_>,
) -> Result<()> {
    require_not_mcp(actor, "verify")?;
    not_implemented()
}

/// Downloads new movements of one account. The request runs between two
/// transactions, never inside one.
pub fn sync(
    _db: &mut Database,
    actor: Actor,
    _account_id: i64,
    _secrets: &dyn SecretStore,
    _transport: &dyn Transport,
    _clock: Clock<'_>,
) -> Result<SyncReport> {
    require_not_mcp(actor, "sync")?;
    not_implemented()
}

/// Syncs every connected account with a token whose last request is older
/// than an hour. One account's failure does not stop the others.
pub fn sync_due(
    _db: &mut Database,
    actor: Actor,
    _secrets: &dyn SecretStore,
    _transport: &dyn Transport,
    _clock: Clock<'_>,
) -> Result<Vec<AccountRun>> {
    require_not_mcp(actor, "sync_due")?;
    not_implemented()
}

/// Every bank account with the state of its connection.
pub fn connections(_db: &mut Database, actor: Actor) -> Result<Vec<ConnectionView>> {
    require_not_mcp(actor, "connections")?;
    not_implemented()
}

/// Suggestions, unmatched and dismissed movements of all accounts.
pub fn overview(_db: &mut Database, actor: Actor) -> Result<BankOverview> {
    require_not_mcp(actor, "overview")?;
    not_implemented()
}

/// The linked payments of an invoice and the suggestions for it.
pub fn invoice_payments(
    _db: &mut Database,
    actor: Actor,
    _invoice_id: Uuid,
) -> Result<InvoicePayments> {
    require_not_mcp(actor, "invoice_payments")?;
    not_implemented()
}

/// Every open or paid invoice, for assigning a movement by hand; best match
/// first, then by due date.
pub fn assignable_invoices(
    _db: &mut Database,
    actor: Actor,
    _movement_id: i64,
) -> Result<Vec<InvoiceCandidate>> {
    require_not_mcp(actor, "assignable_invoices")?;
    not_implemented()
}

/// Links a movement to an invoice and, if the invoice is open, marks it paid
/// on the booking day. `expected` is the kind the user saw; if it changed
/// since, nothing happens (`bank_match_changed`).
pub fn confirm_payment(
    _db: &mut Database,
    actor: Actor,
    _movement_id: i64,
    _invoice_id: Uuid,
    _expected: MatchKind,
) -> Result<()> {
    require_gui(actor, "confirm_payment")?;
    not_implemented()
}

/// Stops suggesting this invoice for this movement.
pub fn reject_match(
    _db: &mut Database,
    actor: Actor,
    _movement_id: i64,
    _invoice_id: Uuid,
) -> Result<()> {
    require_gui(actor, "reject_match")?;
    not_implemented()
}

/// Marks movements as "not an invoice payment", or brings them back.
pub fn set_dismissed(
    _db: &mut Database,
    actor: Actor,
    _movement_ids: &[i64],
    _dismissed: bool,
) -> Result<()> {
    require_gui(actor, "set_dismissed")?;
    not_implemented()
}

/// Placeholder of the contract skeleton; goes away with the last body.
fn not_implemented<T>() -> Result<T> {
    Err(Error::Conflict("bank_not_connected"))
}
