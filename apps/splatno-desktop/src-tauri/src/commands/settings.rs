//! Profile, bank accounts, VAT mode and the watchdog settings.

use splatno_core::domain::actor::Actor;
use splatno_core::domain::obligations::ObligationSettings;
use splatno_core::domain::profile::{NewBankAccount, Profile, VatModeChange};
use splatno_core::service::{self, queries, queries::Settings};
use tauri::State;

use crate::error::CommandResult;
use crate::forms::ObligationSettingsForm;
use crate::state::AppState;

#[tauri::command(async, rename_all = "snake_case")]
pub fn get_settings(state: State<'_, AppState>) -> CommandResult<Settings> {
    state.with_db(|db| Ok(queries::settings(db)?))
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

/// Main or secondary activity, health minimum, tax regime and advances for
/// the watchdog (defaults until first saved).
#[tauri::command(async, rename_all = "snake_case")]
pub fn obligation_settings(state: State<'_, AppState>) -> CommandResult<ObligationSettings> {
    state.with_db(|db| Ok(service::settings::obligation_settings(db)?))
}

#[tauri::command(async, rename_all = "snake_case")]
pub fn save_obligation_settings(
    state: State<'_, AppState>,
    form: ObligationSettingsForm,
) -> CommandResult<ObligationSettings> {
    let settings = form.into_settings()?;
    state.with_db(|db| {
        Ok(service::settings::save_obligation_settings(
            db,
            Actor::Gui,
            settings,
        )?)
    })
}
