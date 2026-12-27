//! Regressions in the database layer: contact search, opening files and
//! rows that must not be replaced.

mod common;

use common::*;
use rusqlite::{Connection, params};
use splatno_core::domain::actor::Actor;
use splatno_core::domain::contact::ContactData;
use splatno_core::{Database, db, service};

// --- contacts -------------------------------------------------------------------

fn named(db: &mut Database, names: &[&str]) {
    for name in names {
        let data = ContactData {
            name: (*name).into(),
            ..demo_customer()
        };
        service::contacts::create_contact(db, Actor::Gui, data).expect("contact");
    }
}

fn search(db: &mut Database, query: &str, limit: u32) -> Vec<String> {
    service::queries::search_contacts(db, query, limit)
        .expect("search")
        .into_iter()
        .map(|c| c.data.name)
        .collect()
}

#[test]
fn contact_search_ignores_the_case_of_czech_letters() {
    let mut db = Database::open_in_memory().expect("open");
    named(&mut db, &["Škoda demo", "ŽLUTÝ KŮŇ", "100% Demo_x"]);
    assert_eq!(search(&mut db, "škoda", 10), ["Škoda demo"]);
    assert_eq!(search(&mut db, " žlutý kůň ", 10), ["ŽLUTÝ KŮŇ"]);
    // Still literal, and still by the start of the IČO.
    assert_eq!(search(&mut db, "0%", 10), ["100% Demo_x"]);
    assert_eq!(search(&mut db, "o_x", 10), ["100% Demo_x"]);
    assert_eq!(search(&mut db, "0000007", 10).len(), 3);
    assert!(search(&mut db, "0078", 10).is_empty());
}

#[test]
fn contacts_are_sorted_as_in_a_czech_index() {
    let mut db = Database::open_in_memory().expect("open");
    named(
        &mut db,
        &[
            "Zeman", "Žák", "chata", "Cihla", "Hora", "Čapek", "Ívan", "Ivo", "dům", "Šíp", "Sova",
        ],
    );
    assert_eq!(
        search(&mut db, "", 20),
        [
            "Cihla", "Čapek", "dům", "Hora", "chata", "Ívan", "Ivo", "Sova", "Šíp", "Zeman", "Žák"
        ]
    );
    assert_eq!(search(&mut db, "", 2), ["Cihla", "Čapek"]);
}

// --- opening files ---------------------------------------------------------------

/// Eight connections race to create each file, as the desktop app, the CLI
/// and the scheduler can on the first start.
#[test]
fn a_new_database_can_be_opened_by_many_at_once() {
    let dir = tempfile::tempdir().expect("tempdir");
    for round in 0..60 {
        let path = dir.path().join(format!("{round}.db"));
        let barrier = std::sync::Barrier::new(8);
        std::thread::scope(|scope| {
            let openers: Vec<_> = (0..8)
                .map(|_| {
                    scope.spawn(|| {
                        barrier.wait();
                        Database::open(&path).map(drop)
                    })
                })
                .collect();
            for opener in openers {
                let result = opener.join().expect("thread");
                assert!(result.is_ok(), "round {round}: {result:?}");
            }
        });
    }
}

#[test]
fn a_foreign_sqlite_file_is_refused_and_left_alone() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("other.db");
    let other = Connection::open(&path).expect("create");
    other
        .execute_batch("CREATE TABLE recipes (id INTEGER PRIMARY KEY); VACUUM;")
        .expect("table");
    drop(other);
    let before = std::fs::read(&path).expect("read");

    let err = Database::open(&path).expect_err("not ours");
    assert_eq!(err.code(), "not_a_splatno_database");
    assert_eq!(std::fs::read(&path).expect("read"), before);
}

// --- replacing rows ----------------------------------------------------------------

/// `INSERT OR REPLACE` deletes the old row without firing a delete trigger.
#[test]
fn issued_rows_cannot_be_replaced() {
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    let issued =
        service::issuing::issue_invoice(&mut db, Actor::Gui, draft.id, today()).expect("issue");
    let other = demo_draft(&mut db, Actor::Gui, &customer);
    let id = issued.id.to_string();

    let copy_columns = "number, status, kind, original_invoice_id, contact_id, supplier_snapshot,
        customer_snapshot, issue_date, taxable_supply_date, due_days, due_date, variable_symbol,
        currency, exchange_rate, language, total_base_minor, total_vat_minor, revision,
        created_by, created_at, updated_at, issued_at";
    // The same id, then another id with the same number.
    for new_id in [id.as_str(), "00000000-0000-0000-0000-000000000001"] {
        let sql = format!(
            "INSERT OR REPLACE INTO invoices (id, note, total_minor, {copy_columns})
             SELECT ?1, 'changed', 1, {copy_columns} FROM invoices WHERE id = ?2"
        );
        let err = db
            .conn()
            .execute(&sql, params![new_id, id])
            .expect_err("invoice");
        assert!(err.to_string().contains("invoice_locked"), "{err}");
    }
    let err = db
        .conn()
        .execute(
            "INSERT OR REPLACE INTO invoice_lines
                 (id, invoice_id, position, description, quantity, unit_price_minor,
                  line_total_minor)
             SELECT id, ?1, 99, 'moved', '1', 1, 1 FROM invoice_lines WHERE invoice_id = ?2",
            params![other.id.to_string(), id],
        )
        .expect_err("line");
    assert!(err.to_string().contains("invoice_locked"), "{err}");
    let err = db
        .conn()
        .execute(
            "INSERT OR REPLACE INTO invoice_documents (invoice_id, kind, content, sha256, created_at)
             VALUES (?1, 'pdf', x'00', 'x', 'x')",
            params![id],
        )
        .expect_err("document");
    assert!(err.to_string().contains("document_immutable"), "{err}");
    let err = db
        .conn()
        .execute(
            "INSERT OR REPLACE INTO audit_log (id, at, actor, entity, entity_id, action)
             VALUES (1, 'x', 'gui', 'x', 'x', 'x')",
            [],
        )
        .expect_err("audit entry");
    assert!(err.to_string().contains("audit_log_append_only"), "{err}");

    let kept = db::invoices::get(db.conn(), issued.id)
        .expect("get")
        .expect("exists");
    assert_eq!(kept, issued);
    service::documents::issued_pdf(&mut db, issued.id).expect("the PDF is still there");
}

/// `UPDATE OR REPLACE` on a draft deletes the issued row whose key it takes,
/// also without firing a delete trigger. Outside tools have foreign keys off.
#[test]
fn an_update_of_a_draft_cannot_replace_issued_rows() {
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    let issued =
        service::issuing::issue_invoice(&mut db, Actor::Gui, draft.id, today()).expect("issue");
    let other = demo_draft(&mut db, Actor::Gui, &customer);
    let (issued_id, draft_id) = (issued.id.to_string(), other.id.to_string());
    let line = "(SELECT min(id) FROM invoice_lines WHERE invoice_id = ?1)";
    let draft_line = "(SELECT min(id) FROM invoice_lines WHERE invoice_id = ?2)";
    let invoice_rowid = "(SELECT rowid FROM invoices WHERE id = ?1)";
    let statements = [
        (
            format!("UPDATE OR REPLACE invoice_lines SET id = {line} WHERE id = {draft_line}"),
            "invoice_locked",
        ),
        (
            format!("UPDATE OR REPLACE invoice_lines SET rowid = {line} WHERE id = {draft_line}"),
            "invoice_locked",
        ),
        (
            "UPDATE OR REPLACE invoices SET id = ?1 WHERE id = ?2".to_owned(),
            "invoice_locked",
        ),
        (
            format!("UPDATE OR REPLACE invoices SET rowid = {invoice_rowid} WHERE id = ?2"),
            "invoice_locked",
        ),
        (
            "UPDATE OR REPLACE invoices
             SET number = (SELECT number FROM invoices WHERE id = ?1) WHERE id = ?2"
                .to_owned(),
            "invoice_number_taken",
        ),
        (
            format!(
                "INSERT OR REPLACE INTO invoices (rowid, id, due_days, currency, language,
                     created_by, created_at, updated_at, status)
                 SELECT {invoice_rowid}, 'new', due_days, currency, language, created_by,
                     created_at, updated_at, 'draft'
                 FROM invoices WHERE id = ?2"
            ),
            "invoice_locked",
        ),
    ];
    for foreign_keys in [true, false] {
        db.conn()
            .pragma_update(None, "foreign_keys", foreign_keys)
            .expect("foreign keys");
        for (sql, code) in &statements {
            let err = db
                .conn()
                .execute(sql, params![issued_id, draft_id])
                .expect_err(sql);
            assert!(err.to_string().contains(code), "{sql}: {err}");
        }
    }
    let kept = |id| db::invoices::get(db.conn(), id).expect("get");
    assert_eq!(kept(issued.id), Some(issued));
    assert_eq!(kept(other.id), Some(other));
}

/// A file at version 9 gains the triggers and keeps its rows.
#[test]
fn version_9_file_gains_the_replace_triggers() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("splatno.db");
    {
        let conn = Connection::open(&path).expect("raw");
        for migration in db::migrations::MIGRATIONS.iter().filter(|m| m.version <= 9) {
            conn.execute_batch(migration.sql).expect("old migration");
        }
        conn.execute(
            "INSERT INTO audit_log (at, actor, entity, entity_id, action)
             VALUES ('x', 'gui', 'x', 'x', 'x')",
            [],
        )
        .expect("old data");
        conn.pragma_update(None, "user_version", 9)
            .expect("version");
    }
    let db = Database::open(&path).expect("migrate");
    assert_eq!(
        db.schema_version().expect("version"),
        db::migrations::LATEST_VERSION
    );
    let replace = "INSERT OR REPLACE INTO audit_log (id, at, actor, entity, entity_id, action)
                   VALUES (1, 'y', 'gui', 'y', 'y', 'y')";
    let err = db.conn().execute(replace, []).expect_err("append-only");
    assert!(err.to_string().contains("audit_log_append_only"), "{err}");
}
