//! Invoice tags: the tag list (managed in Settings) and tagging invoices.

use splatno_core::domain::actor::Actor;
use splatno_core::domain::tag::{Tag, TagData};
use splatno_core::service::tags::{self, TagUsage};
use tauri::State;
use uuid::Uuid;

use crate::error::CommandResult;
use crate::state::AppState;

#[tauri::command(async, rename_all = "snake_case")]
pub fn list_tags(state: State<'_, AppState>) -> CommandResult<Vec<TagUsage>> {
    state.with_db(|db| Ok(tags::list_tags(db)?))
}

#[tauri::command(async, rename_all = "snake_case")]
pub fn create_tag(state: State<'_, AppState>, data: TagData) -> CommandResult<Tag> {
    state.with_db(|db| Ok(tags::create_tag(db, Actor::Gui, data)?))
}

#[tauri::command(async, rename_all = "snake_case")]
pub fn update_tag(state: State<'_, AppState>, id: i64, data: TagData) -> CommandResult<Tag> {
    state.with_db(|db| Ok(tags::update_tag(db, Actor::Gui, id, data)?))
}

#[tauri::command(async, rename_all = "snake_case")]
pub fn delete_tag(state: State<'_, AppState>, id: i64) -> CommandResult<()> {
    state.with_db(|db| Ok(tags::delete_tag(db, Actor::Gui, id)?))
}

#[tauri::command(async, rename_all = "snake_case")]
pub fn set_invoice_tags(
    state: State<'_, AppState>,
    id: Uuid,
    tag_ids: Vec<i64>,
) -> CommandResult<Vec<Tag>> {
    state.with_db(|db| Ok(tags::set_invoice_tags(db, Actor::Gui, id, &tag_ids)?))
}
