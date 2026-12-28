//! Settings › Aktualizace: look for a new version and install it
//! ([`crate::updates`], ADR-0004).
//!
//! The commands return at once and the work runs on its own thread; the
//! window asks [`update_status`] while something runs, because it has no
//! permission to receive events.

use chrono::Utc;
use serde::Serialize;
use splatno_core::domain::actor::Actor;
use splatno_core::domain::update_settings::UpdateSettings;
use splatno_core::service::settings;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_opener::OpenerExt;

use crate::error::{CommandError, CommandResult};
use crate::state::AppState;
use crate::updates::{Plugin, Status, Updates, WAIT_FOR_WORK, after_install, release_page};

/// What the update section shows.
#[derive(Debug, Serialize)]
pub struct UpdateStatus {
    #[serde(flatten)]
    pub status: Status,
    /// `None` when it cannot be read: the database is closed, or an install
    /// is running.
    pub check_on_start: Option<bool>,
}

#[tauri::command(async, rename_all = "snake_case")]
pub fn update_status(state: State<'_, AppState>, updates: State<'_, Updates>) -> UpdateStatus {
    status(&state, &updates)
}

/// Starts looking for a new version.
#[tauri::command(async, rename_all = "snake_case")]
pub fn check_for_update(
    app: AppHandle,
    state: State<'_, AppState>,
    updates: State<'_, Updates>,
) -> CommandResult<UpdateStatus> {
    updates.begin_check()?;
    updates.started(std::thread::Builder::new().spawn(move || {
        let source = app.state::<Plugin>();
        app.state::<Updates>().run_check(source.inner(), Utc::now());
    }));
    Ok(status(&state, &updates))
}

/// Starts downloading and installing `version`, the one the window showed.
/// `without_backup` is the user's answer after the backup failed, or before
/// the download when the database is closed and no backup can be made.
#[tauri::command(async, rename_all = "snake_case")]
pub fn install_update(
    app: AppHandle,
    state: State<'_, AppState>,
    updates: State<'_, Updates>,
    version: String,
    without_backup: bool,
) -> CommandResult<UpdateStatus> {
    updates.begin_install(&version)?;
    updates.started(std::thread::Builder::new().spawn(move || {
        let install = || {
            app.state::<Updates>().run_install(
                app.state::<Plugin>().inner(),
                app.state::<AppState>().inner(),
                without_backup,
                WAIT_FOR_WORK,
            )
        };
        after_install(install, || app.restart(), || show_window(&app));
    }));
    Ok(status(&state, &updates))
}

/// Turns the check when the app starts on or off.
#[tauri::command(async, rename_all = "snake_case")]
pub fn set_update_check(
    state: State<'_, AppState>,
    updates: State<'_, Updates>,
    on: bool,
) -> CommandResult<UpdateStatus> {
    let chosen = UpdateSettings { check_on_start: on };
    state.with_db(|db| Ok(settings::save_update_settings(db, Actor::Gui, chosen)?))?;
    Ok(status(&state, &updates))
}

/// Opens the page of the offered version on GitHub, for the systems where
/// the app does not install itself. No address comes from the window.
#[tauri::command(async, rename_all = "snake_case")]
pub fn open_update_page(app: AppHandle, updates: State<'_, Updates>) -> CommandResult<()> {
    let version = updates
        .status()
        .version
        .ok_or_else(|| CommandError::code("update_not_offered"))?;
    app.opener()
        .open_url(release_page(&version), None::<&str>)
        .map_err(|error| {
            eprintln!("splatno: cannot open the release page: {error}");
            CommandError::code("update_page_not_opened")
        })
}

fn show_window(app: &AppHandle) {
    let shown = app.get_webview_window("main").map(|window| window.show());
    if let Some(Err(error)) = shown {
        eprintln!("splatno: cannot show the window again: {error}");
    }
}

fn status(state: &AppState, updates: &Updates) -> UpdateStatus {
    // First, because it may wait for another command: the status would be
    // old by then.
    let check_on_start = state
        .with_db(|db| Ok(settings::update_settings(db)?.check_on_start))
        .ok();
    UpdateStatus {
        status: updates.status(),
        check_on_start,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;
    use crate::updates::Phase;

    /// An old status would take the cover off the window during an install.
    #[test]
    fn a_status_that_waited_for_the_database_is_not_old() {
        let folder = std::env::temp_dir().join(format!("splatno-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&folder).expect("temporary folder");
        let state = AppState::open(Some(folder.join("splatno.db")));
        let updates = Updates::new(true, true);
        let (asking, asked) = mpsc::channel();
        std::thread::scope(|scope| {
            let (state, updates) = (&state, &updates);
            let answer = state
                .with_db(|_| {
                    let answer = scope.spawn(move || {
                        asking.send(()).expect("the test waits");
                        status(state, updates)
                    });
                    asked.recv().expect("started");
                    // Time to get to the lock. Too little cannot fail the test.
                    std::thread::sleep(Duration::from_millis(200));
                    updates.begin_check()?;
                    Ok(answer)
                })
                .expect("database");
            let answer = answer.join().expect("status");
            assert_eq!(answer.status.phase, Phase::Checking);
            assert_eq!(answer.check_on_start, Some(true));
        });
        drop(state);
        let _ = std::fs::remove_dir_all(&folder);
    }
}
