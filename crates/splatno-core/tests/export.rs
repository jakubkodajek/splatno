//! Full export to JSON, CSV and document files.

mod common;

use chrono::{TimeZone, Utc};
use common::*;
use rusqlite::params;
use splatno_core::backup::files;
use splatno_core::domain::actor::Actor;
use splatno_core::domain::contact::ContactData;
use splatno_core::export;
use splatno_core::service;

#[test]
fn exports_every_table_and_document() {
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    let invoice =
        service::issuing::issue_invoice(&mut db, Actor::Gui, draft.id, today()).expect("issue");
    let pdf = b"%PDF-1.7 demo";
    db.conn()
        .execute(
            "INSERT INTO invoice_documents (invoice_id, kind, content, sha256, created_at)
             VALUES (?1, 'pdf', ?2, ?3, '2026-11-02T00:00:00Z')",
            params![invoice.id.to_string(), &pdf[..], files::sha256_hex(pdf)],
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
