//! Bank connections, downloaded movements and payment suggestions.
//!
//! Commands that may wait for the bank or for a keychain prompt go through
//! [`on_own_db`]: a blocking thread with a second database connection, so
//! the rest of the window keeps working meanwhile. The others are short
//! reads and writes on the shared connection.
//!
//! The token goes one way, from the window to the keychain. No command
//! returns it, and nothing here may log its arguments.

use splatno_core::Database;
use splatno_core::bank::fio::HttpTransport;
use splatno_core::domain::actor::Actor;
use splatno_core::domain::bank_movement::BankProvider;
use splatno_core::domain::payment_match::{CheckReason, MatchKind};
use splatno_core::domain::prague_time::prague_day;
use splatno_core::service::bank::{
    self, BankOverview, ConnectionView, DateGap, Disconnected, InvoiceCandidate, InvoicePayments,
    SyncReport,
};
use splatno_keychain::OsKeychain;
use tauri::{AppHandle, Manager, State};
use uuid::Uuid;

use crate::error::{CommandError, CommandResult};
use crate::state::AppState;

/// Runs `f` on a blocking thread with its own database connection.
async fn on_own_db<T: Send + 'static>(
    app: AppHandle,
    f: impl FnOnce(&mut Database) -> CommandResult<T> + Send + 'static,
) -> CommandResult<T> {
    tauri::async_runtime::spawn_blocking(move || app.state::<AppState>().with_own_db(f))
        .await
        .map_err(|_| CommandError::code("internal"))?
}

#[tauri::command(async, rename_all = "snake_case")]
pub fn bank_connections(state: State<'_, AppState>) -> CommandResult<Vec<ConnectionView>> {
    state.with_db(|db| Ok(bank::connections(db, Actor::Gui)?))
}

/// Leaving Fio also deletes the token from the keychain; the result says
/// whether it may have stayed there.
#[tauri::command(rename_all = "snake_case")]
pub async fn set_bank_provider(
    app: AppHandle,
    account_id: i64,
    provider: BankProvider,
) -> CommandResult<Disconnected> {
    on_own_db(app, move |db| {
        let secrets = OsKeychain::new();
        Ok(bank::set_provider(
            db,
            Actor::Gui,
            account_id,
            provider,
            &secrets,
        )?)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn save_bank_token(app: AppHandle, account_id: i64, token: String) -> CommandResult<()> {
    on_own_db(app, move |db| {
        let secrets = OsKeychain::new();
        Ok(bank::save_token(
            db,
            Actor::Gui,
            account_id,
            &token,
            &secrets,
        )?)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn remove_bank_token(app: AppHandle, account_id: i64) -> CommandResult<Disconnected> {
    on_own_db(app, move |db| {
        let secrets = OsKeychain::new();
        Ok(bank::remove_token(db, Actor::Gui, account_id, &secrets)?)
    })
    .await
}

/// Asks the bank for today only, to check the token. Stores no movement.
#[tauri::command(rename_all = "snake_case")]
pub async fn verify_bank_connection(app: AppHandle, account_id: i64) -> CommandResult<()> {
    on_own_db(app, move |db| {
        Ok(bank::verify(
            db,
            Actor::Gui,
            account_id,
            &OsKeychain::new(),
            &HttpTransport::new(),
            &chrono::Utc::now,
        )?)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn sync_bank_account(app: AppHandle, account_id: i64) -> CommandResult<SyncReport> {
    on_own_db(app, move |db| {
        Ok(bank::sync(
            db,
            Actor::Gui,
            account_id,
            &OsKeychain::new(),
            &HttpTransport::new(),
            &chrono::Utc::now,
        )?)
    })
    .await
}

/// The user has checked the days that were not downloaded. `seen` is the gap
/// the window showed; core refuses if a sync has changed it since.
#[tauri::command(async, rename_all = "snake_case")]
pub fn clear_bank_gap(
    state: State<'_, AppState>,
    account_id: i64,
    seen: DateGap,
) -> CommandResult<()> {
    state.with_db(|db| Ok(bank::clear_gap(db, Actor::Gui, account_id, seen)?))
}

#[tauri::command(async, rename_all = "snake_case")]
pub fn bank_overview(state: State<'_, AppState>) -> CommandResult<BankOverview> {
    state.with_db(|db| Ok(bank::overview(db, Actor::Gui)?))
}

/// The linked bank payments of one invoice and the suggestions for it.
#[tauri::command(async, rename_all = "snake_case")]
pub fn invoice_bank_payments(
    state: State<'_, AppState>,
    id: Uuid,
) -> CommandResult<InvoicePayments> {
    state.with_db(|db| Ok(bank::invoice_payments(db, Actor::Gui, id)?))
}

/// The invoices a movement can be assigned to by hand.
#[tauri::command(async, rename_all = "snake_case")]
pub fn assignable_invoices(
    state: State<'_, AppState>,
    movement_id: i64,
) -> CommandResult<Vec<InvoiceCandidate>> {
    state.with_db(|db| Ok(bank::assignable_invoices(db, Actor::Gui, movement_id)?))
}

/// Links the movement and marks an open invoice paid. `expected` and
/// `expected_reasons` are the kind of match and the reasons for a closer look
/// that the user saw; core refuses if either has changed since.
#[tauri::command(async, rename_all = "snake_case")]
pub fn confirm_bank_payment(
    state: State<'_, AppState>,
    movement_id: i64,
    invoice_id: Uuid,
    expected: MatchKind,
    expected_reasons: Vec<CheckReason>,
) -> CommandResult<()> {
    state.with_db(|db| {
        Ok(bank::confirm_payment(
            db,
            Actor::Gui,
            movement_id,
            invoice_id,
            expected,
            &expected_reasons,
            // The bank books in Prague days, so "not in the future" is
            // judged by the Prague date, not the computer's time zone.
            prague_day(chrono::Utc::now()),
        )?)
    })
}

#[tauri::command(async, rename_all = "snake_case")]
pub fn reject_bank_match(
    state: State<'_, AppState>,
    movement_id: i64,
    invoice_id: Uuid,
) -> CommandResult<()> {
    state.with_db(|db| Ok(bank::reject_match(db, Actor::Gui, movement_id, invoice_id)?))
}

/// Hides movements that are not invoice payments, or brings them back. For a
/// confirmed payment the bank reversed, it closes the notice about it.
#[tauri::command(async, rename_all = "snake_case")]
pub fn set_bank_movements_dismissed(
    state: State<'_, AppState>,
    movement_ids: Vec<i64>,
    dismissed: bool,
) -> CommandResult<()> {
    state.with_db(|db| {
        Ok(bank::set_dismissed(
            db,
            Actor::Gui,
            &movement_ids,
            dismissed,
        )?)
    })
}
