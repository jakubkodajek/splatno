//! Profile, bank accounts and VAT mode.

use serde::Serialize;
use splatno_core::db;
use splatno_core::domain::actor::Actor;
use splatno_core::domain::profile::{BankAccount, NewBankAccount, Profile, VatModeChange};
use splatno_core::service;
use tauri::State;

use crate::error::CommandResult;
use crate::state::AppState;

#[derive(Debug, Serialize)]
pub struct Settings {
    /// The saved profile, or the defaults when none is saved yet.
    pub profile: Profile,
    pub profile_saved: bool,
    pub bank_accounts: Vec<BankAccount>,
    pub vat_history: Vec<VatModeChange>,
}

#[tauri::command(async, rename_all = "snake_case")]
pub fn get_settings(state: State<'_, AppState>) -> CommandResult<Settings> {
    state.with_db(|db| {
        db.read(|tx| {
            let saved = db::profile::get(tx)?;
            Ok(Settings {
                profile_saved: saved.is_some(),
                profile: saved.unwrap_or_default(),
                bank_accounts: db::profile::bank_accounts(tx)?,
                vat_history: db::profile::vat_mode_history(tx)?,
            })
        })
        .map_err(Into::into)
    })
}

#[tauri::command(async, rename_all = "snake_case")]
pub fn save_profile(state: State<'_, AppState>, profile: Profile) -> CommandResult<Profile> {
    state.with_db(|db| Ok(service::profile::save_profile(db, Actor::Gui, profile)?))
}

#[tauri::command(async, rename_all = "snake_case")]
pub fn add_bank_account(state: State<'_, AppState>, account: NewBankAccount) -> CommandResult<i64> {
    state.with_db(|db| Ok(service::profile::add_bank_account(db, Actor::Gui, account)?))
}

#[tauri::command(async, rename_all = "snake_case")]
pub fn set_vat_mode(state: State<'_, AppState>, change: VatModeChange) -> CommandResult<()> {
    state.with_db(|db| Ok(service::profile::set_vat_mode(db, Actor::Gui, change)?))
}
