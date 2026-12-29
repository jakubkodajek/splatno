//! The open database, shared by all commands.

use std::path::PathBuf;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use splatno_core::backup::{self, DueBackup};
use splatno_core::bank::fio::HttpTransport;
use splatno_core::domain::actor::Actor;
use splatno_core::domain::obligations::deadlines::Deadline;
use splatno_core::service::bank;
use splatno_core::service::obligations;
use splatno_core::service::overview::{self, PaymentAlerts};
use splatno_core::service::recurring;
use splatno_core::{Database, paths};
use splatno_keychain::OsKeychain;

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
    /// Code of what was wrong with the last backup, also one that ran in the
    /// background, until one goes well. Settings shows it; without it a
    /// failing daily backup would only be in the log.
    backup_problem: Mutex<Option<&'static str>>,
    gate: Gate,
}

/// Lets an install wait until no command works with the database, and keeps
/// new ones out while it runs: on Windows the installer ends this process,
/// which would cut a backup or a bank download off in the middle.
///
/// It counts instead of locking, because work nests (a bank sync holds its
/// own connection and uses the shared one). Work may therefore still begin
/// while an install waits. Other processes (the CLI, `mcp`) are outside; if
/// one is killed, SQLite rolls its open transaction back.
#[derive(Debug, Default)]
struct Gate {
    work: Mutex<Work>,
    changed: Condvar,
}

#[derive(Debug, Default)]
struct Work {
    running: usize,
    installing: bool,
}

/// One piece of running work; ends when dropped, also by a panic.
struct Running<'a>(&'a Gate);

/// Reopens the gate when dropped, unless the install succeeded.
struct Closed<'a> {
    gate: &'a Gate,
    installed: bool,
}

impl Gate {
    /// The count is right even after a panic, so a poisoned lock is fine.
    fn lock(&self) -> MutexGuard<'_, Work> {
        self.work.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn enter(&self) -> CommandResult<Running<'_>> {
        let mut work = self.lock();
        if work.installing {
            return Err(CommandError::code("update_installing"));
        }
        work.running += 1;
        Ok(Running(self))
    }

    fn close(&self, limit: Duration) -> CommandResult<Closed<'_>> {
        let (mut work, _) = self
            .changed
            .wait_timeout_while(self.lock(), limit, |work| work.running > 0)
            .unwrap_or_else(PoisonError::into_inner);
        if work.running > 0 {
            return Err(CommandError::code("update_busy"));
        }
        if work.installing {
            return Err(CommandError::code("update_installing"));
        }
        work.installing = true;
        Ok(Closed {
            gate: self,
            installed: false,
        })
    }
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.lock().running -= 1;
        self.0.changed.notify_all();
    }
}

impl Drop for Closed<'_> {
    fn drop(&mut self) {
        if !self.installed {
            self.gate.lock().installing = false;
        }
    }
}

/// The backup was written, but it holds data that fail their check.
pub const BACKUP_DATA_DAMAGED: &str = "backup_data_damaged";

/// `$SPLATNO_DB` or the platform's default database path: the window and
/// `Splatno mcp` open the same file.
pub fn database_path() -> Option<PathBuf> {
    std::env::var_os(DB_ENV)
        .map(|path| absolute(PathBuf::from(path)))
        .or_else(paths::default_database_path)
}

/// AI apps get this path in their settings and start Splatno from a folder
/// of their own, where a relative one would name another file.
pub fn absolute(path: PathBuf) -> PathBuf {
    std::path::absolute(&path).unwrap_or(path)
}

impl AppState {
    /// Opens [`database_path`].
    pub fn open_default() -> Self {
        Self::open(database_path())
    }

    pub(crate) fn open(db_path: Option<PathBuf>) -> Self {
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
            backup_problem: Mutex::new(None),
            gate: Gate::default(),
        }
    }

    /// What was wrong with the last backup, if anything.
    pub fn backup_problem(&self) -> Option<&'static str> {
        self.backup_problem.lock().map_or(None, |guard| *guard)
    }

    pub fn set_backup_problem(&self, problem: Option<&'static str>) {
        if let Ok(mut guard) = self.backup_problem.lock() {
            *guard = problem;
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
        let _running = self.gate.enter()?;
        let mut guard = self.db.lock().map_err(|_| CommandError::code("internal"))?;
        match guard.as_mut() {
            Ok(db) => f(db),
            Err(code) => Err(CommandError::code(code)),
        }
    }

    /// Runs `f` on a second connection to the same file, for work that waits
    /// for the bank or for a keychain prompt: the shared connection stays
    /// free for the other commands. Two connections are safe (WAL and the
    /// busy timeout), as with the CLI next to the window. A database the
    /// window could not open is refused with the same code.
    pub fn with_own_db<T>(
        &self,
        f: impl FnOnce(&mut Database) -> CommandResult<T>,
    ) -> CommandResult<T> {
        let _running = self.gate.enter()?;
        if let Some(code) = self.open_error() {
            return Err(CommandError::code(&code));
        }
        let path = self
            .db_path
            .as_ref()
            .ok_or_else(|| CommandError::code("no_data_dir"))?;
        f(&mut Database::open(path)?)
    }

    /// Runs `install` once no command works with the database, waiting for
    /// that up to `limit` (`update_busy`). Meanwhile commands are refused
    /// with `update_installing`; after a failure they work again, after a
    /// success they do not, because the app is about to restart.
    pub fn install_exclusively<T>(
        &self,
        limit: Duration,
        install: impl FnOnce() -> CommandResult<T>,
    ) -> CommandResult<T> {
        let mut closed = self.gate.close(limit)?;
        let result = install();
        closed.installed = result.is_ok();
        result
    }

    /// Downloads new movements of the connected accounts when the app
    /// starts, at most once an hour per account (core's rule). Failures are
    /// logged as codes; Settings shows the last one per account.
    pub fn sync_banks(&self) {
        let result = self.with_own_db(|db| {
            Ok(bank::sync_due(
                db,
                Actor::Gui,
                &OsKeychain::new(),
                &HttpTransport::new(),
                &chrono::Utc::now,
            )?)
        });
        match result {
            Ok(runs) => {
                for run in runs {
                    if let Err(error) = run.result {
                        eprintln!(
                            "splatno: bank account {} not synced ({})",
                            run.bank_account_id,
                            error.code()
                        );
                    }
                }
            }
            Err(error) => eprintln!("splatno: bank sync skipped ({})", error.code),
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
            self.set_backup_problem(due_backup(db));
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

/// The daily backup; returns the code of what was wrong. If today's backup
/// exists already, the data are checked here: the earlier run may have been
/// the OS scheduler's, whose findings only its log has.
///
/// The caller holds the shared connection meanwhile. That is short: under
/// 10 ms on the demo data and 0.15 s for 1000 invoices (48 MB), in an
/// unoptimised build and with the file in the disk cache.
fn due_backup(db: &Database) -> Option<&'static str> {
    let damaged = match backup::run_due_backup(db, Actor::Gui, chrono::Utc::now()) {
        Ok(DueBackup::NotConfigured) => return None,
        Ok(DueBackup::Done(outcome)) => Ok(!outcome.snapshot.problems.is_empty()),
        Ok(DueBackup::AlreadyDone { .. }) => {
            backup::verify_database(db).map(|problems| !problems.is_empty())
        }
        Err(error) => Err(error),
    };
    match damaged {
        Ok(false) => None,
        Ok(true) => {
            eprintln!("splatno: backup: the database holds data that fail their check");
            Some(BACKUP_DATA_DAMAGED)
        }
        Err(error) => {
            eprintln!("splatno: backup: {error}");
            Some(error.code())
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;

    /// How long an install waits for running work.
    const SOON: Duration = Duration::from_secs(5);

    /// A new folder in the system's temporary folder, removed at the end.
    struct TempFolder(PathBuf);

    impl TempFolder {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("splatno-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir(&path).expect("temporary folder");
            TempFolder(path)
        }
    }

    impl Drop for TempFolder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_relative_database_path_becomes_absolute() {
        let path = absolute(PathBuf::from("demo").join("splatno.db"));
        assert!(path.is_absolute(), "{}", path.display());
        assert!(path.ends_with(PathBuf::from("demo").join("splatno.db")));
        assert_eq!(absolute(path.clone()), path);
    }

    /// While a sync waits for the bank, the other commands can read and
    /// write.
    #[test]
    fn the_shared_connection_is_free_during_own_db_work() {
        let folder = TempFolder::new();
        let state = AppState::open(Some(folder.0.join("splatno.db")));
        let profile = state
            .with_own_db(|_waiting| {
                state.with_db(|db| {
                    let profile = splatno_core::domain::profile::Profile::default();
                    Ok(splatno_core::service::profile::save_profile(
                        db,
                        Actor::Gui,
                        splatno_core::domain::profile::Profile {
                            name: "Jan Demo".into(),
                            ..profile
                        },
                    )?)
                })
            })
            .expect("both connections work");
        assert_eq!(profile.name, "Jan Demo");
    }

    /// The backup at start runs behind the window's back, so what it finds
    /// has to be there when the user opens Settings.
    #[test]
    fn a_failed_backup_at_start_is_remembered_until_one_goes_well() {
        let folder = TempFolder::new();
        let backups = folder.0.join("backups");
        let state = AppState::open(Some(folder.0.join("data").join("splatno.db")));
        let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 15).expect("date");
        state.run_due_work(today);
        assert_eq!(state.backup_problem(), None, "off is not a failure");

        let settings = splatno_core::domain::backup::BackupSettings {
            target_dir: Some(backups.clone()),
            ..Default::default()
        };
        state
            .with_db(|db| {
                Ok(splatno_core::service::settings::save_backup_settings(
                    db,
                    Actor::Gui,
                    settings,
                )?)
            })
            .expect("settings");
        state.run_due_work(today);
        assert_eq!(state.backup_problem(), Some("backup_folder_missing"));

        std::fs::create_dir(&backups).expect("backup folder");
        state.run_due_work(today);
        assert_eq!(state.backup_problem(), None);
        state.run_due_work(today);
        assert_eq!(state.backup_problem(), None, "already done today");
    }

    #[test]
    fn own_db_work_reports_why_the_database_is_closed() {
        let state = AppState::open(None);
        let error = state.with_own_db(|_| Ok(())).expect_err("no database");
        assert_eq!(error.code, "no_data_dir");
    }

    #[test]
    fn during_an_install_no_command_touches_the_database() {
        let folder = TempFolder::new();
        let state = AppState::open(Some(folder.0.join("splatno.db")));
        let failed = state.install_exclusively(SOON, || {
            let shared = state.with_db(|_| Ok(())).expect_err("shared connection");
            assert_eq!(shared.code, "update_installing");
            let own = state.with_own_db(|_| Ok(())).expect_err("own connection");
            assert_eq!(own.code, "update_installing");
            Err::<(), _>(CommandError::code("update_install_failed"))
        });
        assert_eq!(failed.expect_err("passed on").code, "update_install_failed");
        // The app goes on after a failure.
        state.with_db(|_| Ok(())).expect("shared connection");
        state.with_own_db(|_| Ok(())).expect("own connection");
    }

    /// A sync holds its own connection and uses the shared one inside. It
    /// has to finish even when an install is already waiting for it.
    #[test]
    fn a_waiting_install_lets_nested_work_finish() {
        let folder = TempFolder::new();
        let state = AppState::open(Some(folder.0.join("splatno.db")));
        let finished = AtomicBool::new(false);
        let (started, working) = mpsc::channel();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                state
                    .with_own_db(|_| {
                        started.send(()).expect("the test waits");
                        // Time for the install to begin waiting.
                        std::thread::sleep(Duration::from_millis(200));
                        state.with_db(|_| Ok(()))?;
                        finished.store(true, Ordering::SeqCst);
                        Ok(())
                    })
                    .expect("nested work");
            });
            working.recv().expect("started");
            state
                .install_exclusively(SOON, || {
                    assert!(finished.load(Ordering::SeqCst), "installed too early");
                    Ok(())
                })
                .expect("free in the end");
        });
    }

    #[test]
    fn an_install_gives_up_when_work_does_not_end() {
        let folder = TempFolder::new();
        let state = AppState::open(Some(folder.0.join("splatno.db")));
        state
            .with_own_db(|_| {
                let error = state
                    .install_exclusively(Duration::from_millis(50), || -> CommandResult<()> {
                        panic!("installed over running work")
                    })
                    .expect_err("busy");
                assert_eq!(error.code, "update_busy");
                state.with_db(|_| Ok(()))
            })
            .expect("the work goes on");
    }

    /// Work that failed or panicked counts as ended.
    #[test]
    fn failed_work_does_not_block_an_install() {
        let folder = TempFolder::new();
        let state = AppState::open(Some(folder.0.join("splatno.db")));
        state
            .with_own_db(|_| Err::<(), _>(CommandError::code("internal")))
            .expect_err("failed");
        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = state.with_own_db(|_| -> CommandResult<()> { panic!("on purpose") });
        }));
        assert!(panicked.is_err());
        state
            .install_exclusively(Duration::from_millis(50), || Ok(()))
            .expect("nothing runs");
    }
}
