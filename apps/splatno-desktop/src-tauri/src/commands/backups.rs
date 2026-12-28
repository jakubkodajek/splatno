//! Settings › Zálohy: the backup folder and a backup now. Core does the work
//! (`splatno_core::backup`); restoring stays in the CLI (`docs/backups.md`).

use std::path::Path;

use chrono::{DateTime, Utc};
use serde::Serialize;
use splatno_core::backup;
use splatno_core::domain::actor::Actor;
use splatno_core::domain::backup::BackupSettings;
use splatno_core::error::{Issue, IssueCode};
use splatno_core::service::settings;
use tauri::State;

use crate::error::{CommandError, CommandResult};
use crate::state::{AppState, BACKUP_DATA_DAMAGED};

/// No backup folder is chosen.
pub(crate) const NOT_CONFIGURED: &str = "backup_not_configured";

/// What the backup section shows.
#[derive(Debug, Serialize)]
pub struct BackupStatus {
    /// `None` until the user has chosen one: nothing is backed up.
    pub folder: Option<String>,
    pub last_backup_at: Option<DateTime<Utc>>,
    /// The folder is on the database's disk, so it does not survive its
    /// failure.
    pub same_volume: bool,
    /// Code of what is wrong with the backups.
    pub problem: Option<&'static str>,
}

#[tauri::command(async, rename_all = "snake_case")]
pub fn backup_status(state: State<'_, AppState>) -> CommandResult<BackupStatus> {
    status(&state)
}

/// Saves the typed folder, which must exist. The numbers of backups to keep
/// stay as they are.
#[tauri::command(async, rename_all = "snake_case")]
pub fn set_backup_folder(
    state: State<'_, AppState>,
    folder: String,
) -> CommandResult<BackupStatus> {
    set_folder(&state, &folder)?;
    status(&state)
}

/// Backs up now. Damaged data do not make this fail, because the backup is
/// written; the status says it.
#[tauri::command(async, rename_all = "snake_case")]
pub fn back_up_now(state: State<'_, AppState>) -> CommandResult<BackupStatus> {
    back_up(&state)?;
    status(&state)
}

fn status(state: &AppState) -> CommandResult<BackupStatus> {
    let settings = state.with_db(|db| Ok(settings::backup_settings(db)?))?;
    let Some(root) = settings.target_dir else {
        return Ok(BackupStatus {
            folder: None,
            last_backup_at: None,
            same_volume: false,
            problem: None,
        });
    };
    // Not inside `with_db`: a sleeping external disk may take long.
    let (last, problem) = if root.is_dir() {
        match backup::latest_snapshot(&root) {
            Ok(last) => (last, state.backup_problem()),
            Err(error) => (None, Some(error.code())),
        }
    } else {
        (None, Some("backup_folder_missing"))
    };
    let placement = state
        .db_path
        .as_ref()
        .and_then(|db_path| backup::check_target(&root, db_path).ok());
    Ok(BackupStatus {
        folder: Some(root.display().to_string()),
        last_backup_at: last.map(|snapshot| snapshot.created_at),
        same_volume: placement.is_some_and(|placement| placement.same_volume),
        problem,
    })
}

fn set_folder(state: &AppState, folder: &str) -> CommandResult<()> {
    // "Copy as path" in the Windows file manager puts quotes around it.
    let folder = folder.trim().trim_matches('"');
    if folder.is_empty() {
        let issue = Issue::new(IssueCode::Required, "target_dir");
        return Err(CommandError::validation(vec![issue]));
    }
    let current = state.with_db(|db| Ok(settings::backup_settings(db)?))?;
    let changed = current.target_dir.as_deref() != Some(Path::new(folder));
    let settings = BackupSettings {
        target_dir: Some(folder.into()),
        ..current
    };
    // Before the folder is looked up: a relative one would be looked up in
    // whatever folder the app was started from.
    let issues = settings.validate();
    if !issues.is_empty() {
        return Err(CommandError::validation(issues));
    }
    if !Path::new(folder).is_dir() {
        return Err(CommandError::code("backup_folder_missing"));
    }
    if let Some(db_path) = &state.db_path {
        backup::check_target(Path::new(folder), db_path)?;
    }
    state.with_db(|db| Ok(settings::save_backup_settings(db, Actor::Gui, settings)?))?;
    // It was about the old folder, unless it is about the data. Saving the
    // same folder again puts nothing right.
    if changed && state.backup_problem() != Some(BACKUP_DATA_DAMAGED) {
        state.set_backup_problem(None);
    }
    Ok(())
}

/// On its own connection: a slow disk must not stop the other commands. Also
/// the backup before an update.
pub(crate) fn back_up(state: &AppState) -> CommandResult<()> {
    let settings = state.with_db(|db| Ok(settings::backup_settings(db)?))?;
    let Some(root) = settings.target_dir.clone() else {
        return Err(CommandError::code(NOT_CONFIGURED));
    };
    let result = state.with_own_db(|db| {
        let done = backup::run_backup(db, Actor::Gui, &root, &settings, Utc::now());
        state.set_backup_problem(match &done {
            Ok(outcome) if outcome.snapshot.problems.is_empty() => None,
            Ok(_) => Some(BACKUP_DATA_DAMAGED),
            Err(error) => Some(error.code()),
        });
        Ok(done?)
    });
    result.map(|_| ())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    struct Bench {
        folder: PathBuf,
        state: AppState,
    }

    impl Bench {
        fn new() -> Self {
            let folder = std::env::temp_dir().join(format!("splatno-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir(&folder).expect("temporary folder");
            let state = AppState::open(Some(folder.join("data").join("splatno.db")));
            Bench { folder, state }
        }

        fn refused(&self, folder: &str) -> CommandError {
            set_folder(&self.state, folder).expect_err("refused")
        }
    }

    impl Drop for Bench {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.folder);
        }
    }

    #[test]
    fn a_folder_is_chosen_and_backed_up_to() {
        let bench = Bench::new();
        let before = status(&bench.state).expect("status");
        assert_eq!(before.folder, None);
        let error = back_up(&bench.state).expect_err("nowhere to back up to");
        assert_eq!(error.code, "backup_not_configured");

        let backups = bench.folder.join("backups");
        std::fs::create_dir(&backups).expect("backup folder");
        let text = backups.display().to_string();
        set_folder(&bench.state, &format!(" \"{text}\" ")).expect("saved");
        let chosen = status(&bench.state).expect("status");
        assert_eq!(chosen.folder.as_deref(), Some(text.as_str()));
        assert_eq!(chosen.last_backup_at, None);
        assert!(chosen.same_volume);

        back_up(&bench.state).expect("backup");
        let done = status(&bench.state).expect("status");
        assert!(done.last_backup_at.is_some());
        assert_eq!(done.problem, None);

        // An unplugged disk is said at once, and a backup there fails.
        std::fs::remove_dir_all(&backups).expect("remove");
        let gone = status(&bench.state).expect("status");
        assert_eq!(gone.problem, Some("backup_folder_missing"));
        let error = back_up(&bench.state).expect_err("no folder");
        assert_eq!(error.code, "backup_folder_missing");
    }

    #[test]
    fn only_another_folder_clears_what_went_wrong() {
        let bench = Bench::new();
        let folders = ["one", "two"].map(|name| {
            let folder = bench.folder.join(name);
            std::fs::create_dir(&folder).expect("backup folder");
            folder.display().to_string()
        });
        set_folder(&bench.state, &folders[0]).expect("saved");
        bench.state.set_backup_problem(Some("io_error"));
        set_folder(&bench.state, &folders[0]).expect("saved again");
        assert_eq!(bench.state.backup_problem(), Some("io_error"));
        set_folder(&bench.state, &folders[1]).expect("another one");
        assert_eq!(bench.state.backup_problem(), None);
    }

    #[test]
    fn a_wrong_folder_is_refused_and_not_saved() {
        let bench = Bench::new();
        let missing = bench.folder.join("missing").display().to_string();
        assert_eq!(bench.refused(&missing).code, "backup_folder_missing");
        let data = bench.folder.join("data").display().to_string();
        assert_eq!(bench.refused(&data).code, "backup_inside_data_dir");
        for (text, code) in [
            (" ", IssueCode::Required),
            ("backups", IssueCode::InvalidFormat),
        ] {
            let error = bench.refused(text);
            assert_eq!(error.issues, [Issue::new(code, "target_dir")]);
        }
        assert_eq!(status(&bench.state).expect("status").folder, None);
    }

    /// Every code this section can show has a sentence.
    #[test]
    fn every_backup_code_is_worded() {
        let catalog = include_str!("../../../src/lib/i18n/cs.ts");
        for code in [
            "backup_not_configured",
            "backup_folder_missing",
            "backup_inside_data_dir",
            "backup_exists",
            "backup_document_name_taken",
            BACKUP_DATA_DAMAGED,
        ] {
            assert!(catalog.contains(&format!("\n    {code}:")), "{code}");
        }
    }
}
