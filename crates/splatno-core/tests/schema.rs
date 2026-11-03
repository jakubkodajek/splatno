//! Storage-level guarantees: migrations, pragmas, integrity triggers.

mod common;

use common::*;
use rusqlite::params;
use splatno_core::db::migrations::LATEST_VERSION;
use splatno_core::domain::actor::Actor;
use splatno_core::{Database, Error, db, service};

#[test]
fn file_database_uses_wal_and_current_schema() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("nested").join("splatno.db");
    let db = Database::open(&path).expect("open");
    let mode: String = db
        .conn()
        .pragma_query_value(None, "journal_mode", |r| r.get(0))
        .expect("pragma");
    assert_eq!(mode, "wal");
    assert_eq!(db.schema_version().expect("version"), LATEST_VERSION);
    let fk: i64 = db
        .conn()
        .pragma_query_value(None, "foreign_keys", |r| r.get(0))
        .expect("pragma");
    assert_eq!(fk, 1);
    drop(db);
    // Opening again runs no migration twice.
    let db = Database::open(&path).expect("reopen");
    assert_eq!(db.schema_version().expect("version"), LATEST_VERSION);
}

#[cfg(unix)]
#[test]
fn new_database_file_is_private() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("splatno.db");
    Database::open(&path).expect("open");
    let mode = std::fs::metadata(&path).expect("meta").permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[cfg(unix)]
#[test]
fn new_data_directory_is_private() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().expect("tempdir");
    let data = dir.path().join("data");
    Database::open(&data.join("splatno.db")).expect("open");
    let mode = std::fs::metadata(&data).expect("meta").permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
}

#[test]
fn newer_schema_is_refused() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("splatno.db");
    drop(Database::open(&path).expect("open"));
    let conn = rusqlite::Connection::open(&path).expect("raw");
    conn.pragma_update(None, "user_version", LATEST_VERSION + 1)
        .expect("bump");
    drop(conn);
    let err = Database::open(&path).expect_err("must refuse");
    assert_eq!(err.code(), "schema_too_new");
}

fn issued_invoice() -> (Database, String) {
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    service::issuing::issue_invoice(&mut db, Actor::Gui, draft.id, today()).expect("issue");
    (db, draft.id.to_string())
}

fn assert_locked(result: rusqlite::Result<usize>) {
    let err = result.expect_err("trigger must refuse");
    assert!(err.to_string().contains("invoice_locked"), "{err}");
}

#[test]
fn trigger_refuses_changes_to_issued_invoice() {
    let (db, id) = issued_invoice();
    let conn = db.conn();
    assert_locked(conn.execute("UPDATE invoices SET note = 'x' WHERE id = ?1", params![id]));
    assert_locked(conn.execute(
        "UPDATE invoices SET total_minor = 1 WHERE id = ?1",
        params![id],
    ));
    assert_locked(conn.execute(
        "UPDATE invoices SET number = '1' WHERE id = ?1",
        params![id],
    ));
    let err = conn
        .execute(
            "UPDATE invoices SET status = 'draft' WHERE id = ?1",
            params![id],
        )
        .expect_err("no way back to draft");
    assert!(
        err.to_string().contains("invalid_status_transition"),
        "{err}"
    );
    assert_locked(conn.execute("DELETE FROM invoices WHERE id = ?1", params![id]));
    assert_locked(conn.execute(
        "UPDATE invoice_lines SET unit_price_minor = 1 WHERE invoice_id = ?1",
        params![id],
    ));
    assert_locked(conn.execute(
        "DELETE FROM invoice_lines WHERE invoice_id = ?1",
        params![id],
    ));
    assert_locked(conn.execute(
        "INSERT INTO invoice_lines (invoice_id, position, description, quantity,
                                    unit_price_minor, line_total_minor)
         VALUES (?1, 99, 'x', '1', 1, 1)",
        params![id],
    ));
}

#[test]
fn trigger_allows_payment_fields_on_issued_invoice() {
    let (db, id) = issued_invoice();
    let changed = db
        .conn()
        .execute(
            "UPDATE invoices SET status = 'paid', paid_at = '2026-11-20',
                                 sent_at = '2026-11-03 10:00:00+00:00'
             WHERE id = ?1",
            params![id],
        )
        .expect("allowed");
    assert_eq!(changed, 1);
}

#[test]
fn audit_log_is_append_only() {
    let (db, _) = issued_invoice();
    let conn = db.conn();
    let update = conn.execute("UPDATE audit_log SET action = 'x'", []);
    let delete = conn.execute("DELETE FROM audit_log", []);
    for result in [update, delete] {
        let err = result.expect_err("append-only");
        assert!(err.to_string().contains("audit_log_append_only"), "{err}");
    }
}

#[test]
fn documents_are_write_once_and_only_for_issued_invoices() {
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    let insert = "INSERT INTO invoice_documents (invoice_id, kind, content, sha256, created_at)
                  VALUES (?1, 'pdf', x'00', 'hash', '2026-11-02')";
    let err = db
        .conn()
        .execute(insert, params![draft.id.to_string()])
        .expect_err("drafts have no documents");
    assert!(err.to_string().contains("invoice_is_draft"), "{err}");

    // Issuing stores the PDF; a second PDF for the same invoice is refused.
    service::issuing::issue_invoice(&mut db, Actor::Gui, draft.id, today()).expect("issue");
    let err = db
        .conn()
        .execute(insert, params![draft.id.to_string()])
        .expect_err("one pdf per invoice");
    assert!(err.to_string().contains("UNIQUE"), "{err}");
    let err = db
        .conn()
        .execute("UPDATE invoice_documents SET content = x'01'", [])
        .expect_err("immutable");
    assert!(err.to_string().contains("document_immutable"), "{err}");
    let err = db
        .conn()
        .execute("DELETE FROM invoice_documents", [])
        .expect_err("immutable");
    assert!(err.to_string().contains("document_immutable"), "{err}");
}

#[test]
fn core_reports_locked_invoice_before_the_trigger() {
    let (mut db, id) = issued_invoice();
    let id = id.parse().expect("uuid");
    let err = service::invoices::update_draft(&mut db, Actor::Gui, id, Default::default(), today())
        .expect_err("locked");
    assert!(
        matches!(err, Error::InvoiceLocked(ref n) if n == "20260001"),
        "{err}"
    );
    let err = service::invoices::delete_draft(&mut db, Actor::Gui, id).expect_err("locked");
    assert_eq!(err.code(), "invoice_locked");
}

#[test]
fn status_moves_forward_only() {
    let (db, id) = issued_invoice();
    let set = |status: &str| {
        db.conn().execute(
            "UPDATE invoices SET status = ?2 WHERE id = ?1",
            params![id, status],
        )
    };
    set("paid").expect("issued -> paid");
    let err = set("issued").expect_err("paid -> issued");
    assert!(
        err.to_string().contains("invalid_status_transition"),
        "{err}"
    );
    set("cancelled").expect("paid -> cancelled");
    let err = set("paid").expect_err("cancelled -> paid");
    assert!(
        err.to_string().contains("invalid_status_transition"),
        "{err}"
    );
}

#[test]
fn duplicate_number_is_a_coded_error() {
    let (mut db, _) = issued_invoice();
    // Simulate a sequence rewound by hand in an SQLite tool.
    db.conn()
        .execute("UPDATE number_sequences SET next_value = 1", [])
        .expect("rewind");
    let customer = db::contacts::get(db.conn(), 1)
        .expect("get")
        .expect("contact");
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    let err = service::issuing::issue_invoice(&mut db, Actor::Gui, draft.id, today())
        .expect_err("number taken");
    assert_eq!(err.code(), "invoice_number_taken");
}
