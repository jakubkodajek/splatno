//! Backups: snapshots, document copies, retention, verify and restore.

mod common;

use std::path::{Path, PathBuf};

use chrono::{DateTime, Duration, TimeZone, Utc};
use common::bank::*;
use common::*;
use rusqlite::params;
use splatno_core::backup::{self, DueBackup, SNAPSHOT_DB_FILE, files, manifest::Manifest};
use splatno_core::domain::actor::Actor;
use splatno_core::domain::backup::BackupSettings;
use splatno_core::domain::payment_match::MatchKind;
use splatno_core::{Database, Error, db, service};
use tempfile::TempDir;

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 11, 2, 21, 59, 0)
        .single()
        .expect("time")
}

/// A file database with one issued invoice that has a stored PDF.
struct Fixture {
    db: Database,
    db_path: PathBuf,
    backups: PathBuf,
    number: String,
    /// The PDF that issuing stored for the invoice.
    pdf: Vec<u8>,
    // Last, so the database is closed before the folder is removed (Windows
    // cannot delete open files).
    _dir: TempDir,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().expect("tempdir");
    let db_path = dir.path().join("data").join("splatno.db");
    let backups = dir.path().join("backups");
    std::fs::create_dir(&backups).expect("backup folder");
    let (mut db, customer) = ready_db_at(&db_path);
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    let invoice =
        service::issuing::issue_invoice(&mut db, Actor::Gui, draft.id, today()).expect("issue");
    let pdf = stored_pdf(&db, invoice.id);
    Fixture {
        db,
        db_path,
        backups,
        number: invoice.number.expect("number"),
        pdf,
        _dir: dir,
    }
}

/// The PDF that issuing rendered and stored.
fn stored_pdf(db: &Database, invoice_id: uuid::Uuid) -> Vec<u8> {
    db.conn()
        .query_row(
            "SELECT content FROM invoice_documents WHERE invoice_id = ?1 AND kind = 'pdf'",
            params![invoice_id.to_string()],
            |row| row.get(0),
        )
        .expect("issuing stores a pdf")
}

fn settings(root: &Path) -> BackupSettings {
    BackupSettings {
        target_dir: Some(root.to_path_buf()),
        ..BackupSettings::default()
    }
}

fn contact_count(db: &Database) -> i64 {
    db.conn()
        .query_row("SELECT count(*) FROM contacts", [], |row| row.get(0))
        .expect("count")
}

#[test]
fn snapshot_holds_database_manifest_and_documents() {
    let f = fixture();
    let outcome = backup::run_backup(&f.db, Actor::Cli, &f.backups, &settings(&f.backups), now())
        .expect("backup");
    let report = outcome.snapshot;
    assert_eq!(report.snapshot.name, "2026-11-02T215900Z");
    assert_eq!(report.issued_invoices, 1);
    assert_eq!(report.documents_total, 1);
    assert_eq!(report.documents_written, 1);
    assert!(report.problems.is_empty());

    let manifest = Manifest::read(&report.snapshot.path).expect("manifest");
    assert_eq!(manifest.issued_invoices[0].number, f.number);
    let pdf = f.backups.join(&manifest.documents[0].file);
    assert_eq!(
        pdf,
        f.backups
            .join("documents")
            .join(format!("{}.pdf", f.number))
    );
    assert_eq!(std::fs::read(&pdf).expect("pdf copy"), f.pdf);

    // The snapshot is a self-contained file that opens as a database.
    let snapshot_db = report.snapshot.path.join(SNAPSHOT_DB_FILE);
    let conn = rusqlite::Connection::open(&snapshot_db).expect("open snapshot");
    let mode: String = conn
        .query_row("PRAGMA journal_mode", [], |row| row.get(0))
        .expect("mode");
    assert_eq!(mode, "delete");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for path in [snapshot_db, pdf] {
            let mode = std::fs::metadata(&path).expect("meta").permissions().mode();
            assert_eq!(mode & 0o777, 0o600, "{}", path.display());
        }
    }

    let verify = backup::verify_snapshot(&report.snapshot.path).expect("verify");
    assert!(verify.is_ok(), "{verify:?}");
    assert_eq!(verify.documents_checked, 1);
    assert!(backup::verify_database(&f.db).expect("live").is_empty());
}

#[test]
fn second_backup_reuses_document_copies() {
    let f = fixture();
    backup::create_snapshot(&f.db, &f.backups, now()).expect("first");
    let second =
        backup::create_snapshot(&f.db, &f.backups, now() + Duration::hours(1)).expect("second");
    assert_eq!(second.documents_written, 0);
    assert_eq!(backup::list_snapshots(&f.backups).expect("list").len(), 2);
    let err = backup::create_snapshot(&f.db, &f.backups, now()).expect_err("same second");
    assert_eq!(err.code(), "backup_exists");
}

#[test]
fn a_taken_document_name_is_never_overwritten() {
    let f = fixture();
    let documents = f.backups.join("documents");
    std::fs::create_dir(&documents).expect("documents");
    let taken = documents.join(format!("{}.pdf", f.number));
    std::fs::write(&taken, b"someone else's file").expect("write");

    let report = backup::create_snapshot(&f.db, &f.backups, now()).expect("backup");
    assert_eq!(std::fs::read(&taken).expect("read"), b"someone else's file");
    let manifest = Manifest::read(&report.snapshot.path).expect("manifest");
    let file = &manifest.documents[0].file;
    assert_ne!(file, &format!("documents/{}.pdf", f.number));
    assert_eq!(std::fs::read(f.backups.join(file)).expect("copy"), f.pdf);
}

#[test]
fn missing_backup_folder_is_not_created() {
    let f = fixture();
    let unmounted = f.backups.join("usb-disk");
    let err = backup::create_snapshot(&f.db, &unmounted, now()).expect_err("missing");
    assert_eq!(err.code(), "backup_folder_missing");
    assert!(!unmounted.exists());
}

#[test]
fn verify_reports_changed_files() {
    let f = fixture();
    let report = backup::create_snapshot(&f.db, &f.backups, now()).expect("backup");
    let manifest = Manifest::read(&report.snapshot.path).expect("manifest");

    // A changed PDF copy: the database is still fine, restore stays possible.
    std::fs::write(f.backups.join(&manifest.documents[0].file), b"tampered").expect("write");
    let verify = backup::verify_snapshot(&report.snapshot.path).expect("verify");
    assert!(verify.can_restore());
    assert_eq!(verify.file_problems[0].code, "document_file_hash_mismatch");

    // A changed database file: not restorable.
    let db_file = report.snapshot.path.join(SNAPSHOT_DB_FILE);
    let mut bytes = std::fs::read(&db_file).expect("read");
    let last = bytes.len() - 1;
    bytes[last] ^= 0xff;
    std::fs::write(&db_file, bytes).expect("write");
    let verify = backup::verify_snapshot(&report.snapshot.path).expect("verify");
    assert!(!verify.can_restore());
    assert_eq!(verify.database_problems[0].code, "database_hash_mismatch");
}

#[test]
fn restore_replaces_data_and_keeps_a_safety_copy() {
    let mut f = fixture();
    let report = backup::create_snapshot(&f.db, &f.backups, now()).expect("backup");

    // Work done after the backup that the restore will roll back.
    service::contacts::create_contact(&mut f.db, Actor::Gui, demo_customer()).expect("contact");
    assert_eq!(contact_count(&f.db), 2);

    let later = now() + Duration::hours(2);
    let err = backup::restore_snapshot(&f.db_path, &report.snapshot.path, Actor::Cli, false, later)
        .expect_err("not empty");
    assert_eq!(err.code(), "restore_target_not_empty");

    let restored =
        backup::restore_snapshot(&f.db_path, &report.snapshot.path, Actor::Cli, true, later)
            .expect("restore");
    // The open connection sees the restored data.
    assert_eq!(contact_count(&f.db), 1);
    assert_eq!(restored.issued_invoices, 1);

    let safety = restored.safety_copy.expect("safety copy");
    let old = Database::open(&safety).expect("open safety copy");
    assert_eq!(contact_count(&old), 2);

    let reopened = Database::open(&f.db_path).expect("reopen");
    let entries =
        db::audit::for_entity(reopened.conn(), "database", &report.snapshot.name).expect("audit");
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].action, "restore");
    assert!(
        backup::verify_database(&reopened)
            .expect("verify")
            .is_empty()
    );
}

#[test]
fn restore_onto_a_new_machine() {
    let f = fixture();
    let report = backup::create_snapshot(&f.db, &f.backups, now()).expect("backup");
    let fresh = f.backups.join("new-machine").join("splatno.db");
    let restored =
        backup::restore_snapshot(&fresh, &report.snapshot.path, Actor::Cli, false, now())
            .expect("restore");
    assert!(restored.safety_copy.is_none());
    let db = Database::open(&fresh).expect("open");
    let invoice = db::invoices::get_by_number(db.conn(), &f.number)
        .expect("query")
        .expect("restored invoice");
    assert!(!invoice.is_draft());
}

#[test]
fn restore_refuses_a_damaged_snapshot() {
    let f = fixture();
    let report = backup::create_snapshot(&f.db, &f.backups, now()).expect("backup");
    std::fs::write(
        report.snapshot.path.join(SNAPSHOT_DB_FILE),
        b"not a database",
    )
    .expect("write");
    let target = f.backups.join("other.db");
    let err = backup::restore_snapshot(&target, &report.snapshot.path, Actor::Cli, true, now())
        .expect_err("damaged");
    assert!(matches!(err, Error::BackupInvalid(_)), "{err}");
    assert!(!target.exists(), "nothing is created for a refused restore");
}

#[test]
fn restore_refuses_a_newer_schema() {
    let f = fixture();
    let report = backup::create_snapshot(&f.db, &f.backups, now()).expect("backup");
    let mut manifest = Manifest::read(&report.snapshot.path).expect("manifest");
    manifest.schema_version = 999;
    manifest.write(&report.snapshot.path).expect("write");
    let err = backup::restore_snapshot(&f.db_path, &report.snapshot.path, Actor::Cli, true, now())
        .expect_err("too new");
    let Error::BackupInvalid(problems) = err else {
        panic!("expected backup_invalid");
    };
    assert_eq!(problems[0].code, "schema_too_new");
}

#[test]
fn ai_clients_cannot_back_up_or_restore() {
    let f = fixture();
    let err = backup::run_backup(&f.db, Actor::Mcp, &f.backups, &settings(&f.backups), now())
        .expect_err("mcp");
    assert_eq!(err.code(), "gui_only");
    let err =
        backup::restore_snapshot(&f.db_path, &f.backups, Actor::Mcp, true, now()).expect_err("mcp");
    assert_eq!(err.code(), "gui_only");
}

#[test]
fn run_due_backs_up_once_a_day() {
    let mut f = fixture();
    let due = backup::run_due_backup(&f.db, Actor::Cli, now()).expect("due");
    assert!(matches!(due, DueBackup::NotConfigured));

    service::settings::save_backup_settings(&mut f.db, Actor::Cli, settings(&f.backups))
        .expect("settings");
    let due = backup::run_due_backup(&f.db, Actor::Cli, now()).expect("due");
    assert!(matches!(due, DueBackup::Done(_)));
    let due = backup::run_due_backup(&f.db, Actor::Cli, now() + Duration::hours(1)).expect("due");
    assert!(matches!(due, DueBackup::AlreadyDone { .. }));
    let due = backup::run_due_backup(&f.db, Actor::Cli, now() + Duration::days(1)).expect("due");
    assert!(matches!(due, DueBackup::Done(_)));
}

#[test]
fn prune_applies_retention_and_never_touches_documents() {
    let f = fixture();
    for day in 0..5 {
        backup::create_snapshot(&f.db, &f.backups, now() + Duration::days(day)).expect("backup");
    }
    // Something that is not a snapshot must survive pruning.
    let notes = f.backups.join("snapshots").join("notes");
    std::fs::create_dir(&notes).expect("notes");

    let report = backup::prune(&f.backups, 2, 0, now() + Duration::days(4)).expect("prune");
    assert_eq!(report.removed.len(), 3);
    assert_eq!(report.kept, 2);
    assert!(notes.exists());
    assert_eq!(backup::list_snapshots(&f.backups).expect("list").len(), 2);
    assert!(
        f.backups
            .join("documents")
            .join(format!("{}.pdf", f.number))
            .exists()
    );
}

/// Security review finding: a snapshot rewritten together with its manifest
/// must not bring back a database without its integrity triggers.
#[test]
fn restore_refuses_a_snapshot_with_a_changed_schema() {
    let f = fixture();
    let report = backup::create_snapshot(&f.db, &f.backups, now()).expect("backup");
    let snapshot_db = report.snapshot.path.join(SNAPSHOT_DB_FILE);
    {
        let conn = rusqlite::Connection::open(&snapshot_db).expect("open");
        conn.execute_batch(
            "DROP TRIGGER invoices_freeze_issued;
             DROP TRIGGER audit_log_no_delete;
             DELETE FROM audit_log;",
        )
        .expect("tamper");
    }
    let mut manifest = Manifest::read(&report.snapshot.path).expect("manifest");
    let (sha256, bytes) = files::sha256_file(&snapshot_db).expect("hash");
    manifest.database.sha256 = sha256;
    manifest.database.bytes = bytes;
    manifest.write(&report.snapshot.path).expect("write");

    let verify = backup::verify_snapshot(&report.snapshot.path).expect("verify");
    assert_eq!(verify.database_problems[0].code, "schema_mismatch");
    assert!(
        verify.database_problems[0]
            .subject
            .contains("trigger invoices_freeze_issued"),
        "{verify:?}"
    );

    let fresh = f.backups.join("victim").join("splatno.db");
    let err = backup::restore_snapshot(&fresh, &report.snapshot.path, Actor::Cli, false, now())
        .expect_err("tampered");
    let Error::BackupInvalid(problems) = err else {
        panic!("expected backup_invalid");
    };
    assert_eq!(problems[0].code, "schema_mismatch");
    assert!(!fresh.exists());
}

#[test]
fn backup_folder_inside_the_data_folder_is_refused() {
    let f = fixture();
    let inside = f.db_path.parent().expect("data dir").join("backups");
    std::fs::create_dir(&inside).expect("dir");
    let err = backup::create_snapshot(&f.db, &inside, now()).expect_err("inside");
    assert_eq!(err.code(), "backup_inside_data_dir");
    let placement = backup::check_target(&f.backups, &f.db_path).expect("outside");
    assert!(placement.same_volume, "temp folders share the volume");
}

/// AC-16: movements, links and the sync state come back; the token does not,
/// because it was never in the file.
#[test]
fn restore_brings_back_bank_movements_and_links() {
    let dir = tempfile::tempdir().expect("tempdir");
    let backups = dir.path().join("backups");
    std::fs::create_dir(&backups).expect("backup folder");
    let mut bench = Bench::connected_at(&dir.path().join("data").join("splatno.db"));
    let invoice = bench.issue("8500.00", date(2026, 12, 1));
    let vs = invoice.variable_symbol.clone().expect("vs");
    bench.sync(&[
        row(1, "2026-12-10", "8500.00").vs(&vs),
        row(2, "2026-12-11", "50.00"),
    ]);
    bench
        .confirm(1, invoice.id, MatchKind::Exact)
        .expect("confirm");
    bench.clock.advance(chrono::Duration::days(150));
    bench.sync(&[]);
    let gap = bench.connection().gap;
    assert!(gap.is_some());
    let report = backup::create_snapshot(&bench.db, &backups, noon()).expect("backup");
    assert!(report.problems.is_empty(), "{:?}", report.problems);

    let fresh = dir.path().join("new-machine").join("splatno.db");
    backup::restore_snapshot(&fresh, &report.snapshot.path, Actor::Cli, false, noon())
        .expect("restore");
    let mut restored = Database::open(&fresh).expect("open");
    let overview = service::bank::overview(&mut restored, Actor::Gui).expect("overview");
    assert_eq!(overview, bench.overview());
    assert_eq!(overview.unmatched.len(), 1);
    let payments =
        service::bank::invoice_payments(&mut restored, Actor::Gui, invoice.id).expect("payments");
    assert_eq!(payments.linked.len(), 1);
    let views = service::bank::connections(&mut restored, Actor::Gui).expect("connections");
    assert_eq!(views[0].synced_to, Some(date(2027, 5, 14)));
    assert_eq!(views[0].gap, gap);
    assert_eq!(files_containing(&backups, TOKEN), Vec::<PathBuf>::new());
    drop((bench, restored)); // close the files before the folder goes (Windows)
}

/// Restores the fixture's backup over a live file that `damage` spoiled, and
/// checks that the data is back and the spoiled file is kept.
fn restores_over(what: &str, damage: impl Fn(&Path)) {
    let f = fixture();
    let report = backup::create_snapshot(&f.db, &f.backups, now()).expect("backup");
    // Closing also empties the `-wal`.
    drop(f.db);
    damage(&f.db_path);
    let spoiled = std::fs::read(&f.db_path).expect("read");
    assert!(Database::open(&f.db_path).is_err(), "{what}: still opens");
    let snapshot = &report.snapshot.path;

    let err = backup::restore_snapshot(&f.db_path, snapshot, Actor::Cli, false, now())
        .expect_err("needs force");
    assert_eq!(err.code(), "restore_target_damaged", "{what}");
    assert_eq!(std::fs::read(&f.db_path).expect("read"), spoiled, "{what}");

    let restored = backup::restore_snapshot(&f.db_path, snapshot, Actor::Cli, true, now())
        .unwrap_or_else(|error| panic!("{what}: {error}"));
    assert_eq!(restored.safety_copy, None, "{what}");
    let aside = restored.damaged_copy.expect("damaged copy");
    let name = aside.file_name().and_then(|n| n.to_str()).expect("name");
    assert_eq!(name, "splatno.db.damaged-2026-11-02T215900Z", "{what}");
    assert_eq!(std::fs::read(&aside).expect("read"), spoiled, "{what}");

    let db = Database::open(&f.db_path).expect("open");
    assert_eq!(contact_count(&db), 1, "{what}");
    assert!(backup::verify_database(&db).expect("verify").is_empty());
    let left = names(f.db_path.parent().expect("folder"));
    assert!(!left.iter().any(|n| n.contains("restoring")), "{left:?}");
}

/// The names in a folder.
fn names(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .expect("read folder")
        .map(|entry| entry.expect("entry").file_name().to_string_lossy().into())
        .collect()
}

#[test]
fn restore_replaces_a_damaged_live_database_and_keeps_it() {
    restores_over("not a database", |db| {
        std::fs::write(db, b"garbage ".repeat(1000)).expect("write");
    });
    restores_over("cut short", |db| {
        let bytes = std::fs::read(db).expect("read");
        std::fs::write(db, &bytes[..5000]).expect("write");
    });
    restores_over("overwritten schema page", |db| {
        let mut bytes = std::fs::read(db).expect("read");
        bytes[100..4096].fill(0xff);
        std::fs::write(db, bytes).expect("write");
    });
    restores_over("newer Splatno", |db| {
        let conn = rusqlite::Connection::open(db).expect("open");
        conn.pragma_update(None, "user_version", 999)
            .expect("version");
    });
}

/// Every page of the file, and the whole file, overwritten with one byte:
/// SQLite answers differently depending on what the page held, sometimes with
/// "database or disk is full". Whatever it says, the backup can be restored
/// and what was there is kept.
#[test]
fn restore_works_whichever_page_is_damaged() {
    const PAGE: usize = 4096;
    let f = fixture();
    let report = backup::create_snapshot(&f.db, &f.backups, now()).expect("backup");
    drop(f.db);
    let healthy = std::fs::read(&f.db_path).expect("read");
    let folder = f.db_path.parent().expect("folder");
    let pages = healthy.len() / PAGE;
    let ranges = (0..pages)
        .map(|page| page * PAGE..(page + 1) * PAGE)
        .chain(std::iter::once(0..healthy.len()));
    let mut swapped = 0;
    for range in ranges {
        for fill in [0x00, 0xFF, 0x5A] {
            let what = format!("{range:?} filled with {fill:#x}");
            std::fs::remove_dir_all(folder).expect("clean");
            std::fs::create_dir(folder).expect("folder");
            let mut spoiled = healthy.clone();
            spoiled[range.clone()].fill(fill);
            std::fs::write(&f.db_path, &spoiled).expect("damage");

            let snapshot = &report.snapshot.path;
            let restored = backup::restore_snapshot(&f.db_path, snapshot, Actor::Cli, true, now())
                .unwrap_or_else(|error| panic!("{what}: {error}"));
            match (restored.damaged_copy, restored.safety_copy) {
                (Some(aside), None) => {
                    swapped += 1;
                    assert_eq!(std::fs::read(aside).expect("read"), spoiled, "{what}");
                }
                (None, Some(copy)) => assert!(copy.exists(), "{what}"),
                other => panic!("{what}: nothing kept: {other:?}"),
            }
            let db = Database::open(&f.db_path).expect("open");
            assert_eq!(contact_count(&db), 1, "{what}");
            assert!(backup::verify_database(&db).expect("verify").is_empty());
        }
    }
    assert!(swapped > pages, "{swapped} of {}", 3 * (pages + 1));
}

/// Checking a damaged database ends with a list of problems, not an error.
#[test]
fn damage_that_stops_the_check_is_a_problem() {
    const PAGE: usize = 4096;
    let f = fixture();
    drop(f.db);
    let healthy = std::fs::read(&f.db_path).expect("read");
    let mut found = 0;
    for page in 1..healthy.len() / PAGE {
        let mut spoiled = healthy.clone();
        spoiled[page * PAGE..(page + 1) * PAGE].fill(0xFF);
        std::fs::write(&f.db_path, &spoiled).expect("damage");
        if let Ok(db) = Database::open(&f.db_path) {
            let problems =
                backup::verify_database(&db).unwrap_or_else(|error| panic!("page {page}: {error}"));
            assert!(!problems.is_empty(), "page {page}");
            found += usize::from(problems.iter().any(|p| p.code == "database_unreadable"));
        }
    }
    assert!(found > 0, "no page stops the check any more");
}

/// On Unix an open file can be renamed, and the program that has it open
/// would go on writing invoices into the file put aside.
#[test]
fn restore_does_not_rename_a_database_another_program_has_open() {
    type Damage = fn(&Database, &Path);
    let damages: [(&str, Damage); 2] = [
        ("written by a newer Splatno", |open, _| {
            open.conn()
                .pragma_update(None, "user_version", 999)
                .expect("version");
        }),
        ("not a database any more", |open, path| {
            // Otherwise the good pages in the `-wal` would hide the damage.
            let sql = "PRAGMA wal_checkpoint(FULL)";
            open.conn()
                .query_row(sql, [], |_| Ok(()))
                .expect("checkpoint");
            std::fs::write(path, b"garbage ".repeat(1000)).expect("write");
        }),
    ];
    for (what, damage) in damages {
        let f = fixture();
        let report = backup::create_snapshot(&f.db, &f.backups, now()).expect("backup");
        damage(&f.db, &f.db_path);
        let restore =
            || backup::restore_snapshot(&f.db_path, &report.snapshot.path, Actor::Cli, true, now());
        let err = restore().expect_err("open elsewhere");
        assert_eq!(err.code(), "restore_target_in_use", "{what}");
        let left = names(f.db_path.parent().expect("folder"));
        assert!(!left.iter().any(|n| n.contains("damaged")), "{left:?}");

        drop(f.db);
        assert!(restore().expect("closed").damaged_copy.is_some(), "{what}");
    }
}

#[test]
fn restore_moves_the_side_files_of_a_damaged_database_away() {
    let f = fixture();
    let report = backup::create_snapshot(&f.db, &f.backups, now()).expect("backup");
    drop(f.db);
    std::fs::write(&f.db_path, b"garbage ".repeat(1000)).expect("write");
    let folder = f.db_path.parent().expect("folder");
    std::fs::write(folder.join("splatno.db-wal"), b"old wal").expect("wal");
    let restored =
        backup::restore_snapshot(&f.db_path, &report.snapshot.path, Actor::Cli, true, now())
            .expect("restore");
    let aside = restored.damaged_copy.expect("damaged copy");
    let wal = format!("{}-wal", aside.display());
    // SQLite may have reset a log it could not read before we moved it.
    assert!(
        !folder.join("splatno.db-wal").exists() || Path::new(&wal).exists(),
        "{:?}",
        names(folder)
    );
    let db = Database::open(&f.db_path).expect("open");
    assert!(backup::verify_database(&db).expect("verify").is_empty());
}

#[test]
fn two_backups_and_restores_in_one_second_both_succeed() {
    let f = fixture();
    let first = backup::run_backup(&f.db, Actor::Cli, &f.backups, &settings(&f.backups), now())
        .expect("first");
    let second = backup::run_backup(&f.db, Actor::Cli, &f.backups, &settings(&f.backups), now())
        .expect("second");
    let (first, second) = (first.snapshot.snapshot, second.snapshot.snapshot);
    assert_eq!(first.name, "2026-11-02T215900Z");
    assert_eq!(second.name, "2026-11-02T215901Z");

    let restore = || {
        backup::restore_snapshot(&f.db_path, &second.path, Actor::Cli, true, now())
            .expect("restore")
            .safety_copy
            .expect("safety copy")
    };
    let copies = [restore(), restore()];
    assert_ne!(copies[0], copies[1]);
    assert!(copies.iter().all(|copy| copy.exists()));
}

#[test]
fn a_failed_backup_leaves_no_unfinished_folder() {
    let f = fixture();
    // A file where the folder of document copies belongs.
    std::fs::write(f.backups.join("documents"), b"in the way").expect("write");
    backup::create_snapshot(&f.db, &f.backups, now()).expect_err("cannot write documents");
    assert_eq!(names(&f.backups.join("snapshots")), Vec::<String>::new());
}

/// Other programs number their schemas too, so a version is not proof.
#[test]
fn another_programs_database_with_a_version_is_refused_unchanged() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("other.sqlite");
    let conn = rusqlite::Connection::open(&path).expect("open");
    conn.execute_batch("CREATE TABLE notes (text TEXT); PRAGMA user_version = 3;")
        .expect("schema");
    drop(conn);
    let before = std::fs::read(&path).expect("read");
    let err = Database::open(&path).expect_err("foreign");
    assert_eq!(err.code(), "not_a_splatno_database");
    assert_eq!(std::fs::read(&path).expect("read"), before);
    assert_eq!(names(dir.path()), ["other.sqlite"]);
}
