//! The open database, shared by all commands.

use std::path::PathBuf;
use std::sync::Mutex;

use splatno_core::backup::{self, DueBackup};
use splatno_core::domain::actor::Actor;
use splatno_core::domain::obligations::deadlines::Deadline;
use splatno_core::service::obligations;
use splatno_core::service::overview::{self, PaymentAlerts};
use splatno_core::service::recurring;
use splatno_core::{Database, paths};

use crate::error::{CommandError, CommandResult};

/// Environment variable that points the app at another database file, for
/// trying things out on a demo copy.
const DB_ENV: &str = "SPLATNO_DB";

/// Holds the database, or the code of the error that stopped it from
/// opening, so the window can explain the problem instead of failing to start.
#[derive(Debug)]
pub struct AppState {
    pub db_path: Option<PathBuf>,
    db: Mutex<Result<Database, String>>,
}

/// `$SPLATNO_DB` or the platform's default database path: the window and
/// `Splatno mcp` open the same file.
pub fn database_path() -> Option<PathBuf> {
    std::env::var_os(DB_ENV)
        .map(PathBuf::from)
        .or_else(paths::default_database_path)
}

impl AppState {
    /// Opens [`database_path`].
    pub fn open_default() -> Self {
        let db_path = database_path();
        let db = match &db_path {
            None => Err("no_data_dir".to_owned()),
            Some(path) => Database::open(path).map_err(|error| {
                eprintln!("splatno: cannot open {}: {error}", path.display());
                error.code().to_owned()
            }),
        };
        AppState {
            db_path,
            db: Mutex::new(db),
        }
    }

    /// The code of the error that kept the database closed, if any.
    pub fn open_error(&self) -> Option<String> {
        match self.db.lock() {
            Ok(guard) => guard.as_ref().err().cloned(),
            Err(_) => Some("internal".to_owned()),
        }
    }

    /// Runs `f` with the database locked. Commands are short, so one lock
    /// for the whole app is enough; core opens its own transactions.
    pub fn with_db<T>(
        &self,
        f: impl FnOnce(&mut Database) -> CommandResult<T>,
    ) -> CommandResult<T> {
        let mut guard = self.db.lock().map_err(|_| CommandError::code("internal"))?;
        match guard.as_mut() {
            Ok(db) => f(db),
            Err(code) => Err(CommandError::code(code)),
        }
    }

    /// The scheduled work of `splatno run-due`, run once when the app
    /// starts so drafts from recurring templates and the daily backup catch
    /// up after days the computer was off (docs/scheduling.md). Both steps
    /// are idempotent, so running them next to an OS scheduler is harmless.
    /// Failures are logged; the next start or `run-due` tries again.
    pub fn run_due_work(&self, today: chrono::NaiveDate) {
        let result = self.with_db(|db| {
            match recurring::run_due(db, Actor::Gui, today) {
                Ok(report) => {
                    for created in &report.created {
                        eprintln!(
                            "splatno: recurring draft created from \"{}\" for {}",
                            created.template_name, created.occurrence_on
                        );
                    }
                    for failure in &report.failed {
                        eprintln!(
                            "splatno: recurring template \"{}\" failed ({})",
                            failure.template_name, failure.code
                        );
                    }
                }
                Err(error) => eprintln!("splatno: recurring templates: {error}"),
            }
            match backup::run_due_backup(db, Actor::Gui, chrono::Utc::now()) {
                Ok(DueBackup::Done(outcome)) if !outcome.snapshot.problems.is_empty() => {
                    eprintln!("splatno: backup found documents that fail their hash check");
                }
                Ok(_) => {}
                Err(error) => eprintln!("splatno: backup: {error}"),
            }
            Ok(())
        });
        if let Err(error) = result {
            eprintln!("splatno: scheduled work skipped: {error:?}");
        }
    }

    /// Overdue and soon-due invoices, or `None` (logged) if the database
    /// cannot be read.
    pub fn payment_alerts(&self, today: chrono::NaiveDate) -> Option<PaymentAlerts> {
        match self.with_db(|db| Ok(overview::payment_alerts(db, today)?)) {
            Ok(alerts) => Some(alerts),
            Err(error) => {
                eprintln!("splatno: payment alerts skipped: {error:?}");
                None
            }
        }
    }

    /// Tax and insurance deadlines in the next days
    /// ([`obligations::ALERT_HORIZON_DAYS`]), or `None` (logged) if the
    /// database cannot be read.
    pub fn obligation_alerts(&self, today: chrono::NaiveDate) -> Option<Vec<Deadline>> {
        match self.with_db(|db| Ok(obligations::obligation_alerts(db, today)?)) {
            Ok(deadlines) => Some(deadlines),
            Err(error) => {
                eprintln!("splatno: obligation alerts skipped: {error:?}");
                None
            }
        }
    }
}
