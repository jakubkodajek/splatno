//! The scheduled work of an installed app (`service::scheduled`): the order
//! of the steps, and that a failed one does not stop the others.

mod common;

use std::cell::RefCell;

use common::bank::{FakeTransport, TOKEN, noon};
use common::{ready_db_at, today};
use splatno_core::bank::{BankToken, MemorySecretStore, SecretError, SecretStore};
use splatno_core::domain::actor::Actor;
use splatno_core::domain::backup::BackupSettings;
use splatno_core::domain::bank_movement::BankProvider;
use splatno_core::service::scheduled::{self, Io};
use splatno_core::{Database, backup, service};

/// A keychain that is locked and notes how many backups exist when asked.
struct Watching<'a> {
    backups: &'a std::path::Path,
    seen: RefCell<Vec<usize>>,
}

impl SecretStore for Watching<'_> {
    fn get(&self, _key: &str) -> Result<Option<BankToken>, SecretError> {
        let count = backup::list_snapshots(self.backups).expect("list").len();
        self.seen.borrow_mut().push(count);
        Err(SecretError::Locked)
    }
    fn set(&self, _key: &str, _token: &BankToken) -> Result<(), SecretError> {
        Err(SecretError::Locked)
    }
    fn delete(&self, _key: &str) -> Result<(), SecretError> {
        Err(SecretError::Locked)
    }
}

/// Runs the work; returns whether it succeeded, the output and the
/// diagnostics.
fn run(db: &mut Database, secrets: &dyn SecretStore) -> (bool, Vec<String>, Vec<String>) {
    let (out, err) = (RefCell::new(Vec::new()), RefCell::new(Vec::new()));
    let ok = scheduled::run_worded(
        db,
        Actor::Cli,
        today(),
        &Io {
            secrets,
            transport: &FakeTransport::default(),
            clock: &noon,
            out: &|line| out.borrow_mut().push(line.to_string()),
            err: &|line| err.borrow_mut().push(line.to_string()),
        },
    );
    (ok, out.into_inner(), err.into_inner())
}

/// The same lines as `run_due_without_a_connection_prints_as_before` expects
/// of `splatno run-due` (crates/splatno-cli/tests/bank.rs).
#[test]
fn nothing_due_prints_what_the_cli_prints() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (mut db, _) = ready_db_at(&dir.path().join("splatno.db"));
    let (ok, out, err) = run(&mut db, &MemorySecretStore::new());
    assert!(ok);
    assert_eq!(
        out,
        [
            "recurring: nothing due",
            "payments: nothing overdue or due soon, no invoice waiting to be sent",
            "obligations: nothing due in the next 7 days",
        ]
    );
    assert_eq!(err, ["backup: skipped, no backup folder configured"]);
}

#[test]
fn the_bank_comes_last_and_a_failure_stops_nothing() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (mut db, _) = ready_db_at(&dir.path().join("data").join("splatno.db"));
    let memory = MemorySecretStore::new();
    let (cli, fio) = (Actor::Cli, BankProvider::Fio);
    service::bank::set_provider(&mut db, cli, 1, fio, &memory).expect("Fio");
    service::bank::save_token(&mut db, cli, 1, TOKEN, &memory).expect("token");
    let backups = dir.path().join("backups");
    let settings = BackupSettings {
        target_dir: Some(backups.clone()),
        ..BackupSettings::default()
    };
    service::settings::save_backup_settings(&mut db, cli, settings).expect("save");

    let watching = Watching {
        backups: &backups,
        seen: RefCell::default(),
    };
    // The backup folder is missing: the steps after the backup still run.
    let (ok, out, err) = run(&mut db, &watching);
    assert!(!ok);
    assert_eq!(out.len(), 3, "{out:?}");
    assert_eq!(err.len(), 3, "{err:?}");
    assert!(err[0].starts_with("backup: "), "{err:?}");
    assert!(err[0].ends_with("(backup_folder_missing)"), "{err:?}");
    assert!(err[1].ends_with("(keychain_locked)"), "{err:?}");
    assert!(err[2].starts_with("Error: "), "{err:?}");

    std::fs::create_dir(&backups).expect("backup folder");
    let (ok, out, _) = run(&mut db, &watching);
    assert!(!ok, "a locked keychain fails the run");
    assert!(out[1].starts_with("backup: "), "{out:?}");
    assert_eq!(watching.seen.into_inner(), [0, 1]);
}
