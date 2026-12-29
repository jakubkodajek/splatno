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

/// The database itself refuses obligation settings the domain would refuse,
/// and allows only one row.
#[test]
fn obligation_settings_checks() {
    let db = Database::open_in_memory().expect("open");
    let conn = db.conn();
    let insert = |columns: &str, values: &str| {
        conn.execute(
            &format!(
                "INSERT INTO obligation_settings (id, updated_at{columns})
                 VALUES (1, '2027-01-01T00:00:00Z'{values})"
            ),
            [],
        )
    };
    for (columns, values) in [
        (", activity", ", 'part_time'"),
        (", tax_regime", ", 'flat'"),
        (", flat_tax_band", ", 0"),
        (", flat_tax_band", ", 4"),
        (", health_minimum", ", 2"),
        (", student", ", -1"),
        (", reduced_start", ", 3"),
        // The reduced start needs a start date.
        (", reduced_start", ", 1"),
        (", started_on", ", '1989-12-31'"),
        (", started_on", ", '2101-01-01'"),
        (", started_on", ", '1. 1. 2027'"),
        (", social_advance_minor", ", -1"),
        (", health_advance_minor", ", 1000000001"),
        (", last_tax_minor", ", -100"),
        (", activity", ", NULL"),
    ] {
        let result = insert(columns, values);
        assert!(result.is_err(), "{columns} = {values} must be refused");
    }
    insert(
        ", started_on, social_advance_minor, last_tax_minor",
        ", '2027-03-01', 528100, 1000000000",
    )
    .expect("valid row");
    let second = conn.execute(
        "INSERT INTO obligation_settings (id, updated_at) VALUES (2, 'x')",
        [],
    );
    assert!(second.is_err(), "only one row");
    let stored = db::obligation_settings::get(conn).expect("read");
    assert_eq!(stored.social_advance.map(|a| a.minor()), Some(528_100));
    assert_eq!(stored.flat_tax_band, 1);
    assert!(stored.health_minimum);
}

/// A file at version 4 (before the obligations watchdog) gains the
/// `obligation_settings` table, and reading it gives the defaults.
#[test]
fn version_4_file_migrates_to_obligation_settings() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("splatno.db");
    {
        let conn = rusqlite::Connection::open(&path).expect("raw");
        for migration in db::migrations::MIGRATIONS.iter().filter(|m| m.version <= 4) {
            conn.execute_batch(migration.sql).expect("old migration");
        }
        conn.pragma_update(None, "user_version", 4)
            .expect("version");
    }
    let db = Database::open(&path).expect("migrate");
    assert_eq!(db.schema_version().expect("version"), LATEST_VERSION);
    assert_eq!(
        service::settings::obligation_settings(&db).expect("read"),
        splatno_core::domain::obligations::ObligationSettings::default()
    );
}

// --- 0009: bank sync (AC-13) ---------------------------------------------------

const BANK_TABLES: [&str; 4] = [
    "bank_connections",
    "bank_movements",
    "bank_payment_links",
    "bank_match_rejections",
];

/// Inserts a movement of account 1 directly.
fn insert_movement(db: &Database, id: i64, amount_minor: i64) -> rusqlite::Result<usize> {
    db.conn().execute(
        "INSERT INTO bank_movements (id, bank_account_id, provider, bank_ref, booked_on,
                                     amount_minor, currency, downloaded_at)
         VALUES (?1, 1, 'fio', ?1, '2026-11-20', ?2, 'CZK', '2026-11-20T10:00:00Z')",
        params![id, amount_minor],
    )
}

fn link(db: &Database, movement: i64, invoice: &str) -> rusqlite::Result<usize> {
    db.conn().execute(
        "INSERT INTO bank_payment_links (movement_id, invoice_id, match_kind, created_by,
                                         created_at)
         VALUES (?1, ?2, 'exact', 'gui', '2026-11-20T10:00:00Z')",
        params![movement, invoice],
    )
}

fn assert_refused(result: rusqlite::Result<usize>, code: &str) {
    let err = result.expect_err("must be refused");
    assert!(err.to_string().contains(code), "{err}");
}

#[test]
fn stored_movements_are_immutable() {
    let (db, id) = issued_invoice();
    insert_movement(&db, 1, 850_000).expect("movement");
    let mut stmt = db
        .conn()
        .prepare("SELECT name FROM pragma_table_info('bank_movements')")
        .expect("prepare");
    let columns: Vec<String> = stmt
        .query_map([], |r| r.get(0))
        .expect("query")
        .collect::<Result<_, _>>()
        .expect("columns");
    assert_eq!(columns.len(), 20);
    for column in columns.iter().filter(|c| *c != "dismissed_at") {
        // A changed value that satisfies the type and the checks, so only
        // the trigger can refuse it.
        let value = match column.as_str() {
            "id" | "amount_minor" => "77",
            "bank_account_id" => "bank_account_id + 1",
            "provider" => "'moneta'",
            "booked_on" => "'2026-11-21'",
            "currency" => "'EUR'",
            _ => "'changed'",
        };
        assert_refused(
            db.conn()
                .execute(&format!("UPDATE bank_movements SET {column} = {value}"), []),
            "bank_movement_immutable",
        );
    }
    // Dismissing is the one change, there and back.
    for value in ["'2026-11-21T10:00:00Z'", "NULL"] {
        db.conn()
            .execute(
                &format!("UPDATE bank_movements SET dismissed_at = {value}"),
                [],
            )
            .expect("dismissed_at may change");
    }

    link(&db, 1, &id).expect("link");
    assert!(
        db.conn().execute("DELETE FROM bank_movements", []).is_err(),
        "a linked movement stays"
    );
}

/// Without the trigger the foreign key would refuse this too, but only while
/// foreign keys are switched on. The code proves which of them did.
#[test]
fn a_trigger_keeps_linked_movements() {
    let (db, id) = issued_invoice();
    insert_movement(&db, 1, 850_000).expect("movement");
    link(&db, 1, &id).expect("link");
    assert_refused(
        db.conn().execute("DELETE FROM bank_movements", []),
        "bank_movement_immutable",
    );
}

#[test]
fn payment_links_are_final() {
    let (db, id) = issued_invoice();
    insert_movement(&db, 1, 850_000).expect("movement");
    link(&db, 1, &id).expect("link");
    for sql in [
        "UPDATE bank_payment_links SET match_kind = 'manual'",
        "UPDATE bank_payment_links SET created_at = 'x'",
        "DELETE FROM bank_payment_links",
    ] {
        assert_refused(db.conn().execute(sql, []), "bank_link_immutable");
    }
    // One movement pays one invoice.
    assert!(link(&db, 1, &id).is_err());
}

/// `INSERT OR REPLACE` deletes the old row without firing a delete trigger,
/// so it needs triggers of its own.
#[test]
fn replacing_a_linked_movement_or_a_link_is_refused() {
    let (db, id) = issued_invoice();
    insert_movement(&db, 1, 850_000).expect("movement");
    insert_movement(&db, 2, 850_000).expect("movement");
    link(&db, 1, &id).expect("link");

    let replace = |row_id: i64, bank_ref: &str| {
        db.conn().execute(
            "INSERT OR REPLACE INTO bank_movements
                 (id, bank_account_id, provider, bank_ref, booked_on, amount_minor,
                  currency, downloaded_at)
             VALUES (?1, 1, 'fio', ?2, '2026-11-21', 5, 'CZK', 'x')",
            params![row_id, bank_ref],
        )
    };
    // The same row, then another row with the bank's ID of the linked one.
    assert_refused(replace(1, "99"), "bank_movement_immutable");
    assert_refused(replace(3, "1"), "bank_movement_immutable");
    let replaced = db.conn().execute(
        "INSERT OR REPLACE INTO bank_payment_links
             (movement_id, invoice_id, match_kind, created_by, created_at)
         VALUES (1, ?1, 'manual', 'gui', 'y')",
        params![id],
    );
    assert_refused(replaced, "bank_link_immutable");

    let kept: (i64, String) = db
        .conn()
        .query_row(
            "SELECT m.amount_minor, l.created_at FROM bank_movements m
             JOIN bank_payment_links l ON l.movement_id = m.id WHERE m.id = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("both rows are still there");
    assert_eq!(kept.0, 850_000);
    assert_ne!(kept.1, "y");
    // The triggers guard linked movements only.
    link(&db, 2, &id).expect("another movement may still be linked");
}

/// The same trick changes an unlinked movement, which may be linked later.
#[test]
fn an_unlinked_movement_cannot_be_replaced_with_other_content() {
    let (db, _) = issued_invoice();
    insert_movement(&db, 1, 500).expect("movement");
    // The same row, then another row with the bank's ID of the first.
    for (row_id, bank_ref) in [(1, "99"), (3, "1")] {
        let result = db.conn().execute(
            "INSERT OR REPLACE INTO bank_movements
                 (id, bank_account_id, provider, bank_ref, booked_on, amount_minor,
                  currency, downloaded_at)
             VALUES (?1, 1, 'fio', ?2, '2026-11-20', 999, 'CZK', 'x')",
            params![row_id, bank_ref],
        );
        assert_refused(result, "bank_movement_immutable");
    }
    let kept: (i64, String, i64) = db
        .conn()
        .query_row(
            "SELECT id, bank_ref, amount_minor FROM bank_movements",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .expect("one row");
    assert_eq!(kept, (1, "1".to_owned(), 500));
}

/// An INTEGER PRIMARY KEY that is NULL gets the next row id, and a BEFORE
/// trigger does not see which one.
#[test]
fn a_link_without_movement_id_cannot_point_to_an_outgoing_movement() {
    let (db, id) = issued_invoice();
    insert_movement(&db, 1, -850_000).expect("outgoing");
    let result = db.conn().execute(
        "INSERT INTO bank_payment_links (movement_id, invoice_id, match_kind, created_by,
                                         created_at)
         VALUES (NULL, ?1, 'exact', 'gui', 'x')",
        params![id],
    );
    assert_refused(result, "bank_link_invalid");
}

#[test]
fn only_incoming_payments_of_issued_invoices_can_be_linked() {
    let (mut db, id) = issued_invoice();
    let customer = db::contacts::get(db.conn(), 1)
        .expect("get")
        .expect("contact");
    let draft = demo_draft(&mut db, Actor::Gui, &customer).id.to_string();
    insert_movement(&db, 1, 850_000).expect("incoming");
    insert_movement(&db, 2, -850_000).expect("outgoing");
    insert_movement(&db, 3, 0).expect("zero");
    assert_refused(link(&db, 1, &draft), "bank_link_invalid");
    assert_refused(link(&db, 2, &id), "bank_link_invalid");
    assert_refused(link(&db, 3, &id), "bank_link_invalid");

    // A credit note, copied from the invoice because core cannot issue one
    // yet.
    db.conn()
        .execute_batch(
            "CREATE TEMP TABLE copy AS SELECT * FROM invoices WHERE number = '20260001';
             UPDATE copy SET id = 'credit', number = 'D1', kind = 'credit_note',
                             original_invoice_id = id;
             INSERT INTO main.invoices SELECT * FROM copy;
             DROP TABLE copy;",
        )
        .expect("credit note");
    assert_refused(link(&db, 1, "credit"), "bank_link_invalid");
    db.conn()
        .execute(
            "UPDATE invoices SET status = 'cancelled' WHERE id = ?1",
            params![id],
        )
        .expect("cancel");
    assert_refused(link(&db, 1, &id), "bank_link_invalid");
    assert!(link(&db, 1, "missing").is_err(), "foreign key");
}

#[test]
fn bank_rows_are_checked() {
    let (db, _) = issued_invoice();
    let conn = db.conn();
    insert_movement(&db, 1, 100).expect("movement");
    // The bank's ID is unique per account and provider.
    let twin = conn.execute(
        "INSERT INTO bank_movements (bank_account_id, provider, bank_ref, booked_on,
                                     amount_minor, currency, downloaded_at)
         VALUES (1, 'fio', '1', '2026-11-21', 5, 'CZK', 'x')",
        [],
    );
    assert_refused(twin, "bank_movement_immutable");
    let movement = |provider: &str, bank_ref: &str, day: &str, currency: &str| {
        conn.execute(
            "INSERT INTO bank_movements (bank_account_id, provider, bank_ref, booked_on,
                                         amount_minor, currency, downloaded_at)
             VALUES (1, ?1, ?2, ?3, 5, ?4, 'x')",
            params![provider, bank_ref, day, currency],
        )
    };
    assert_refused(movement("none", "2", "2026-11-21", "CZK"), "CHECK");
    assert_refused(movement("fio", "", "2026-11-21", "CZK"), "CHECK");
    assert_refused(movement("fio", "2", "21. 11. 2026", "CZK"), "CHECK");
    assert_refused(movement("fio", "2", "2026-11-21", "CZKK"), "CHECK");
    movement("fio", "2", "2026-11-21", "USD").expect("any currency code");

    let connection = |columns: &str, values: &str| {
        conn.execute(
            &format!(
                "INSERT INTO bank_connections (bank_account_id, updated_at, provider{columns})
                 VALUES (1, 'x', {values})"
            ),
            [],
        )
    };
    for (columns, values) in [
        ("", "'kb'"),
        (", token_saved_at", "'none', 'x'"),
        (", token_saved_at", "'other', 'x'"),
        (", last_error", "'fio', 'bank_busy'"),
        (", last_error_at", "'fio', 'x'"),
        (", download_error", "'fio', 'bank_bad_response'"),
        (", download_error_at", "'fio', 'x'"),
        (", synced_to", "'fio', 'yesterday'"),
    ] {
        assert_refused(connection(columns, values), "CHECK");
    }
    connection(
        ", token_saved_at, last_error, last_error_at, synced_to",
        "'fio', 'x', 'bank_busy', 'x', '2026-11-21'",
    )
    .expect("valid row");
}

/// The days no request covered are stored as a pair.
#[test]
fn a_gap_has_both_days_or_none() {
    let (db, _) = issued_invoice();
    let connection = |from: Option<&str>, to: Option<&str>| {
        db.conn().execute(
            "INSERT INTO bank_connections (bank_account_id, updated_at, provider, gap_from, gap_to)
             VALUES (1, 'x', 'fio', ?1, ?2)",
            params![from, to],
        )
    };
    let (first, last) = (Some("2026-11-01"), Some("2026-11-02"));
    for (from, to) in [(first, None), (None, last), (Some("yesterday"), last)] {
        assert_refused(connection(from, to), "CHECK");
    }
    connection(first, last).expect("both days");
    db.conn()
        .execute(
            "UPDATE bank_connections SET gap_from = NULL, gap_to = NULL",
            [],
        )
        .expect("no gap");
}

/// A file at version 8 (before the bank sync) gains the bank tables and
/// keeps its invoices.
#[test]
fn version_8_file_migrates_to_bank_sync() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("splatno.db");
    {
        let conn = rusqlite::Connection::open(&path).expect("raw");
        for migration in db::migrations::MIGRATIONS.iter().filter(|m| m.version <= 8) {
            conn.execute_batch(migration.sql).expect("old migration");
        }
        conn.execute(
            "INSERT INTO contacts (name, created_at, updated_at) VALUES ('Jan Demo', 'x', 'x')",
            [],
        )
        .expect("old data");
        conn.pragma_update(None, "user_version", 8)
            .expect("version");
    }
    let db = Database::open(&path).expect("migrate");
    assert_eq!(db.schema_version().expect("version"), LATEST_VERSION);
    let count = |table: &str| -> rusqlite::Result<i64> {
        db.conn()
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
    };
    assert_eq!(count("contacts").expect("contacts"), 1);
    for table in BANK_TABLES {
        assert_eq!(count(table).expect(table), 0);
    }
}

/// A version 9 file with an issued invoice upgrades with all its rows, and
/// 0010 then protects them. The rows it refuses cannot be in an old file:
/// the UNIQUE constraints of 0001 have always refused a second one.
#[test]
fn version_9_file_with_issued_invoices_migrates_to_no_replace() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("splatno.db");
    let (mut db, customer) = ready_db_at(&path);
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    let issued =
        service::issuing::issue_invoice(&mut db, Actor::Gui, draft.id, today()).expect("issue");
    let open_draft = demo_draft(&mut db, Actor::Gui, &customer);
    db.conn()
        .execute_batch(
            "DROP TRIGGER invoices_no_replace;
             DROP TRIGGER invoices_no_replace_update;
             DROP TRIGGER invoices_no_replace_number;
             DROP TRIGGER invoice_lines_no_replace;
             DROP TRIGGER invoice_lines_no_replace_update;
             DROP TRIGGER invoice_documents_no_replace;
             DROP TRIGGER audit_log_no_replace;
             DROP TABLE IF EXISTS update_settings;
             PRAGMA user_version = 9;",
        )
        .expect("back to version 9");
    assert_eq!(
        db::migrations::schema_of(db.conn()).expect("schema"),
        db::migrations::expected_schema(9).expect("version 9"),
    );
    let columns = "number, status, kind, supplier_snapshot, customer_snapshot, issue_date,
        due_days, due_date, currency, language, total_base_minor, total_vat_minor, total_minor,
        revision, created_by, created_at, updated_at, issued_at";
    let id = issued.id.to_string();
    let copy_invoice = |verb: &str| {
        format!(
            "{verb} INTO invoices (id, {columns}) SELECT 'x', {columns} FROM invoices WHERE id = ?1"
        )
    };
    let copy_document = |verb: &str| {
        format!(
            "{verb} INTO invoice_documents (invoice_id, kind, content, sha256, created_at)
             SELECT invoice_id, kind, content, sha256, created_at FROM invoice_documents
             WHERE invoice_id = ?1"
        )
    };
    for sql in [copy_invoice("INSERT"), copy_document("INSERT")] {
        let err = db.conn().execute(&sql, [&id]).expect_err("a duplicate");
        assert!(err.to_string().contains("UNIQUE"), "{err}");
    }
    drop(db);

    let mut db = Database::open(&path).expect("migrate");
    assert_eq!(db.schema_version().expect("version"), LATEST_VERSION);
    assert_eq!(
        db::migrations::schema_of(db.conn()).expect("schema"),
        db::migrations::expected_schema(LATEST_VERSION).expect("latest"),
    );
    let kept = db::invoices::get(db.conn(), issued.id).expect("get");
    assert_eq!(kept.as_ref(), Some(&issued));
    service::documents::issued_pdf(&mut db, issued.id).expect("the PDF is still there");
    assert_refused(
        db.conn().execute(&copy_invoice("INSERT OR REPLACE"), [&id]),
        "invoice_locked",
    );
    assert_refused(
        db.conn()
            .execute(&copy_document("INSERT OR REPLACE"), [&id]),
        "document_immutable",
    );

    // Splatno's own writes go on.
    let next = service::issuing::issue_invoice(&mut db, Actor::Gui, open_draft.id, today())
        .expect("issue after the upgrade");
    assert_ne!(next.number, issued.number);
}

/// The update setting is one row with an on/off value.
#[test]
fn update_settings_checks() {
    let db = Database::open_in_memory().expect("open");
    let conn = db.conn();
    conn.execute(
        "INSERT INTO update_settings (id, updated_at) VALUES (1, '2026-12-28T00:00:00Z')",
        [],
    )
    .expect("valid row");
    let on: bool = conn
        .query_row("SELECT check_on_start FROM update_settings", [], |row| {
            row.get(0)
        })
        .expect("read");
    assert!(on, "on by default");
    for (sql, why) in [
        (
            "UPDATE update_settings SET check_on_start = 2",
            "not a flag",
        ),
        (
            "UPDATE update_settings SET check_on_start = -1",
            "not a flag",
        ),
        (
            "UPDATE update_settings SET check_on_start = NULL",
            "no value",
        ),
        (
            "UPDATE update_settings SET check_on_start = 'yes'",
            "a text",
        ),
        ("UPDATE update_settings SET updated_at = NULL", "no time"),
        (
            "INSERT INTO update_settings (id, updated_at) VALUES (2, 'x')",
            "a second row",
        ),
    ] {
        assert!(conn.execute(sql, []).is_err(), "{why}: {sql}");
    }
}

/// A file at version 10 (before the updates) gains the table and keeps its
/// invoices, still locked.
#[test]
fn version_10_file_migrates_to_update_settings() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("splatno.db");
    let (mut db, customer) = ready_db_at(&path);
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    let issued =
        service::issuing::issue_invoice(&mut db, Actor::Gui, draft.id, today()).expect("issue");
    db.conn()
        .execute_batch("DROP TABLE IF EXISTS update_settings; PRAGMA user_version = 10;")
        .expect("back to version 10");
    assert_eq!(
        db::migrations::schema_of(db.conn()).expect("schema"),
        db::migrations::expected_schema(10).expect("version 10"),
    );
    drop(db);

    let db = Database::open(&path).expect("migrate");
    assert_eq!(db.schema_version().expect("version"), LATEST_VERSION);
    let rows: i64 = db
        .conn()
        .query_row("SELECT count(*) FROM update_settings", [], |row| row.get(0))
        .expect("the new table");
    assert_eq!(rows, 0, "never saved, so the defaults apply");
    let kept = db::invoices::get(db.conn(), issued.id).expect("get");
    assert_eq!(kept, Some(issued.clone()));
    assert_locked(db.conn().execute(
        "UPDATE invoices SET note = 'x' WHERE id = ?1",
        params![issued.id.to_string()],
    ));
}
