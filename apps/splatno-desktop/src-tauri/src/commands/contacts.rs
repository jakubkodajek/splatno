//! Contacts and the ARES lookup.

use splatno_core::ares;
use splatno_core::db;
use splatno_core::domain::actor::Actor;
use splatno_core::domain::contact::{Contact, ContactData};
use splatno_core::error::Error;
use splatno_core::service;
use tauri::State;

use crate::error::{CommandError, CommandResult};
use crate::state::AppState;

/// How many contacts the list shows at most.
const LIST_LIMIT: u32 = 500;

#[tauri::command(async, rename_all = "snake_case")]
pub fn list_contacts(state: State<'_, AppState>, query: String) -> CommandResult<Vec<Contact>> {
    state.with_db(|db| Ok(db::contacts::search(db.conn(), &query, LIST_LIMIT)?))
}

#[tauri::command(async, rename_all = "snake_case")]
pub fn get_contact(state: State<'_, AppState>, id: i64) -> CommandResult<Contact> {
    state.with_db(|db| {
        db::contacts::get(db.conn(), id)?.ok_or_else(|| {
            CommandError::from(Error::NotFound {
                entity: "contact",
                id: id.to_string(),
            })
        })
    })
}

#[tauri::command(async, rename_all = "snake_case")]
pub fn create_contact(state: State<'_, AppState>, data: ContactData) -> CommandResult<Contact> {
    state.with_db(|db| Ok(service::contacts::create_contact(db, Actor::Gui, data)?))
}

#[tauri::command(async, rename_all = "snake_case")]
pub fn update_contact(
    state: State<'_, AppState>,
    id: i64,
    data: ContactData,
) -> CommandResult<Contact> {
    state.with_db(|db| Ok(service::contacts::update_contact(db, Actor::Gui, id, data)?))
}

/// Fetches company data for an IČO from ARES. Nothing is saved: the window
/// fills the contact form with the result and the user saves it.
#[tauri::command(rename_all = "snake_case")]
pub async fn lookup_ares(ico: String) -> CommandResult<ContactData> {
    let ico = ares::checked_ico(&ico)?;
    tauri::async_runtime::spawn_blocking(move || ares::fetch(&ico))
        .await
        .map_err(|_| CommandError::code("internal"))?
        .map_err(CommandError::from)
}
