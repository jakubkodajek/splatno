//! Full export to JSON, CSV and document files.

mod common;

use chrono::{TimeZone, Utc};
use common::bank::*;
use common::*;
use rusqlite::params;
use splatno_core::domain::actor::Actor;
use splatno_core::domain::contact::ContactData;
use splatno_core::domain::payment_match::MatchKind;
use splatno_core::export;
use splatno_core::service;

#[test]
fn exports_every_table_and_document() {
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    let invoice =
        service::issuing::issue_invoice(&mut db, Actor::Gui, draft.id, today()).expect("issue");
    // Issuing rendered and stored the PDF.
    let pdf: Vec<u8> = db
        .conn()
        .query_row(
            "SELECT content FROM invoice_documents WHERE invoice_id = ?1",
            params![invoice.id.to_string()],
            |row| row.get(0),
        )
        .expect("pdf");
    // A contact whose name would be a formula in a spreadsheet.
    service::contacts::create_contact(
        &mut db,
        Actor::Mcp,
        ContactData {
            name: "=HYPERLINK(\"http://example.invalid\")".into(),
            ..ContactData::default()
        },
    )
    .expect("contact");

    let parent = tempfile::tempdir().expect("tempdir");
    let now = Utc
        .with_ymd_and_hms(2026, 11, 2, 22, 0, 0)
        .single()
        .expect("time");
    let report = export::export_all(&mut db, Actor::Cli, parent.path(), now).expect("export");
    assert_eq!(
        report.path,
        parent.path().join("splatno-export-2026-11-02T220000Z")
    );
    assert_eq!(
        (report.contacts, report.invoices, report.documents),
        (2, 1, 1)
    );
    assert!(report.problems.is_empty());

    let number = invoice.number.expect("number");
    let pdf_copy = report.path.join("documents").join(format!("{number}.pdf"));
    assert_eq!(std::fs::read(pdf_copy).expect("pdf"), pdf);

    let json: serde_json::Value = serde_json::from_slice(
        &std::fs::read(report.path.join("splatno-export.json")).expect("json"),
    )
    .expect("parse");
    assert_eq!(json["invoices"][0]["number"], number.as_str());
    assert_eq!(
        json["invoices"][0]["lines"].as_array().map(Vec::len),
        Some(2)
    );
    assert_eq!(json["profile"]["name"], "Jan Demo");
    assert!(
        json["audit_log"]
            .as_array()
            .is_some_and(|log| !log.is_empty())
    );

    let invoices = std::fs::read_to_string(report.path.join("invoices.csv")).expect("csv");
    assert!(
        invoices
            .lines()
            .nth(1)
            .is_some_and(|row| row.contains(&number))
    );
    assert!(invoices.contains("8500.00"));
    let lines = std::fs::read_to_string(report.path.join("invoice_lines.csv")).expect("csv");
    assert_eq!(lines.lines().count(), 3);
    let contacts = std::fs::read_to_string(report.path.join("contacts.csv")).expect("csv");
    assert!(contacts.contains("'=HYPERLINK"), "{contacts}");

    // A second export in the same second does not overwrite the first.
    let err = export::export_all(&mut db, Actor::Cli, parent.path(), now).expect_err("exists");
    assert_eq!(err.code(), "export_exists");
    let err = export::export_all(&mut db, Actor::Mcp, parent.path(), now).expect_err("mcp");
    assert_eq!(err.code(), "gui_only");
}

/// AC-16: bank data is in the export, and bank text cannot become a formula.
#[test]
fn exports_bank_movements_and_links() {
    let mut bench = Bench::connected();
    let invoice = bench.issue("8500.00", date(2026, 12, 1));
    let vs = invoice.variable_symbol.clone().expect("vs");
    bench.sync(&[
        row(1, "2026-12-10", "8500.00").vs(&vs),
        row(2, "2026-12-11", "50.00")
            .text(10, "=HYPERLINK(\"http://example.invalid\")")
            .text(16, "@SUM(A1)"),
        row(3, "2026-12-12", "-1234.50"),
    ]);
    bench
        .confirm(1, invoice.id, MatchKind::Exact)
        .expect("confirm");
    let second = bench.movement(2);
    service::bank::reject_match(&mut bench.db, Actor::Gui, second, invoice.id).expect("reject");

    // Until 14 May 2027; the oldest day to ask for is 15 February.
    bench.clock.advance(chrono::Duration::days(150));
    bench.sync(&[]);

    let parent = tempfile::tempdir().expect("tempdir");
    let report =
        export::export_all(&mut bench.db, Actor::Cli, parent.path(), noon()).expect("export");
    let json: serde_json::Value = serde_json::from_slice(
        &std::fs::read(report.path.join("splatno-export.json")).expect("json"),
    )
    .expect("parse");
    assert_eq!(json["format"], 1, "only additions");
    for (table, rows) in [
        ("bank_connections", 1),
        ("bank_movements", 3),
        ("bank_payment_links", 1),
        ("bank_match_rejections", 1),
    ] {
        assert_eq!(json[table].as_array().map(Vec::len), Some(rows), "{table}");
    }
    assert_eq!(json["bank_movements"][0]["bank_ref"], "1");
    assert_eq!(json["bank_movements"][0]["amount"], 850_000);
    assert_eq!(json["bank_connections"][0]["provider"], "fio");
    assert_eq!(
        json["bank_connections"][0]["gap"],
        serde_json::json!({ "from": "2026-12-15", "to": "2027-02-14" })
    );

    let csv = std::fs::read_to_string(report.path.join("bank_movements.csv")).expect("csv");
    assert_eq!(csv.lines().count(), 4, "{csv}");
    assert!(csv.contains("8500.00"), "{csv}");
    assert!(csv.contains("'=HYPERLINK"), "{csv}");
    assert!(csv.contains("'@SUM"), "{csv}");
    // Numbers stay numbers.
    assert!(csv.contains(",-1234.50"), "{csv}");
}

fn read_json(report: &export::ExportReport) -> serde_json::Value {
    let bytes = std::fs::read(report.path.join("splatno-export.json")).expect("json");
    serde_json::from_slice(&bytes).expect("parse")
}

/// Fails when a migration adds a table that `export::TABLES` does not name.
#[test]
fn every_table_of_the_schema_is_exported() {
    let (mut db, _) = ready_db();
    let in_schema: Vec<String> = db
        .conn()
        .prepare(
            "SELECT name FROM sqlite_schema
             WHERE type = 'table' AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\' ORDER BY name",
        )
        .expect("prepare")
        .query_map([], |row| row.get(0))
        .expect("query")
        .collect::<Result<_, _>>()
        .expect("names");
    let mut listed: Vec<&str> = export::TABLES.iter().map(|(table, _)| *table).collect();
    listed.sort_unstable();
    assert_eq!(in_schema, listed);

    let parent = tempfile::tempdir().expect("tempdir");
    let report = export::export_all(&mut db, Actor::Cli, parent.path(), noon()).expect("export");
    let json = read_json(&report);
    for (table, key) in export::TABLES {
        if let Some(key) = key {
            assert!(json.get(key).is_some(), "{table}: no {key:?} in the export");
        }
    }
}

#[test]
fn exports_templates_sequences_and_settings() {
    use splatno_core::domain::recurring::{Schedule, TemplateData};
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    service::issuing::issue_invoice(&mut db, Actor::Gui, draft.id, today()).expect("issue");
    let data = TemplateData {
        name: "Měsíční vývoj".into(),
        contact_id: customer.id,
        schedule: Schedule {
            day_of_month: 1,
            interval_months: 1,
        },
        active: true,
        lines: vec![line("Vývoj", rust_decimal::Decimal::ONE, "800")],
        ..TemplateData::default()
    };
    service::recurring::create_template(&mut db, Actor::Gui, data, today()).expect("template");
    service::recurring::run_due(&mut db, Actor::Cli, date(2026, 12, 1)).expect("run");
    let parent = tempfile::tempdir().expect("tempdir");
    let mut backup = service::settings::backup_settings(&db).expect("settings");
    backup.target_dir = Some(parent.path().join("backups"));
    backup.keep_daily = 9;
    service::settings::save_backup_settings(&mut db, Actor::Cli, backup).expect("save");

    let report = export::export_all(&mut db, Actor::Cli, parent.path(), noon()).expect("export");
    let json = read_json(&report);
    let template = &json["recurring_templates"][0];
    assert_eq!(template["name"], "Měsíční vývoj", "{template}");
    assert_eq!(template["lines"].as_array().map(Vec::len), Some(1));
    assert_eq!(json["recurring_runs"].as_array().map(Vec::len), Some(1));
    assert_eq!(json["number_sequences"].as_array().map(Vec::len), Some(1));
    assert_eq!(json["backup_settings"]["keep_daily"], 9);
    assert!(json["obligation_settings"].is_null(), "never saved");
}

#[test]
fn two_exports_at_once_both_succeed() {
    let (mut db, _) = ready_db();
    let parent = tempfile::tempdir().expect("tempdir");
    let first = export::export_now(&mut db, Actor::Cli, parent.path()).expect("first");
    let second = export::export_now(&mut db, Actor::Cli, parent.path()).expect("second");
    assert_ne!(first.path, second.path);
}

#[test]
fn a_failed_export_leaves_nothing_behind() {
    let (mut db, _) = ready_db();
    db.conn()
        .execute_batch("DROP TABLE tags")
        .expect("spoil the database");
    let parent = tempfile::tempdir().expect("tempdir");
    export::export_all(&mut db, Actor::Cli, parent.path(), noon()).expect_err("no such table");
    assert_eq!(std::fs::read_dir(parent.path()).expect("dir").count(), 0);
}

/// The table is written with SQL, so this checks the export alone.
#[test]
fn exports_the_update_setting() {
    let (mut db, _) = ready_db();
    let parent = tempfile::tempdir().expect("tempdir");
    let before = export::export_now(&mut db, Actor::Cli, parent.path()).expect("export");
    let json = read_json(&before);
    assert_eq!(
        json.get("update_settings"),
        Some(&serde_json::Value::Null),
        "never saved"
    );
    db.conn()
        .execute(
            "INSERT INTO update_settings (id, check_on_start, updated_at) VALUES (1, 0, 'x')",
            [],
        )
        .expect("setting");
    let after = export::export_now(&mut db, Actor::Cli, parent.path()).expect("export");
    assert_eq!(
        read_json(&after)["update_settings"]["check_on_start"],
        false
    );
}
