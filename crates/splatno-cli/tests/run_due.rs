//! End-to-end: a template created through the CLI turns into a draft when
//! `splatno run-due` runs on its date.

use std::path::Path;
use std::process::{Command, Output};

use splatno_core::Database;
use splatno_core::db::invoices::{InvoiceFilter, list};
use splatno_core::domain::actor::Actor;
use splatno_core::domain::address::Address;
use splatno_core::domain::contact::ContactData;
use splatno_core::service;

/// Runs the binary with `today` as the date (test builds read
/// `SPLATNO_TEST_TODAY`; release builds ignore it).
fn splatno(db: &Path, today: &str, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_splatno"))
        .env("SPLATNO_TEST_TODAY", today)
        .arg("--db")
        .arg(db)
        .args(args)
        .output()
        .expect("run splatno")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn run_due_creates_draft_from_template() {
    let dir = tempfile::tempdir().expect("temp dir");
    let db_path = dir.path().join("splatno.db");
    let contact_id = {
        let mut db = Database::open(&db_path).expect("open");
        let contact = ContactData {
            name: "Odběratel s.r.o.".into(),
            address: Address {
                street: "Demo 1".into(),
                city: "Praha".into(),
                postal_code: "110 00".into(),
                country: "CZ".into(),
            },
            ..ContactData::default()
        };
        service::contacts::create_contact(&mut db, Actor::Gui, contact)
            .expect("contact")
            .id
    };

    let template = dir.path().join("template.json");
    std::fs::write(
        &template,
        format!(
            r#"{{
  "name": "Monthly development",
  "contact_id": {contact_id},
  "schedule": {{ "day_of_month": 1, "interval_months": 1 }},
  "starts_on": "2026-11-02",
  "active": true,
  "lines": [{{ "description": "Development {{PREV_MM}}/{{PREV_YYYY}}",
              "quantity": "160", "unit": "h", "unit_price": 80000 }}]
}}"#
        ),
    )
    .expect("write template");

    let created = splatno(
        &db_path,
        "2026-11-02",
        &["recurring", "create", template.to_str().expect("utf-8")],
    );
    assert!(created.status.success(), "{created:?}");
    assert!(stdout(&created).contains("next 2026-12-01"), "{created:?}");

    let early = splatno(&db_path, "2026-11-30", &["run-due"]);
    assert!(early.status.success(), "{early:?}");
    assert!(stdout(&early).contains("nothing due"));

    let due = splatno(&db_path, "2026-12-01", &["run-due"]);
    assert!(due.status.success(), "{due:?}");
    assert!(stdout(&due).contains("for 2026-12-01"), "{due:?}");

    let db = Database::open(&db_path).expect("open");
    let filter = InvoiceFilter {
        limit: 10,
        ..InvoiceFilter::default()
    };
    let drafts = list(db.conn(), &filter).expect("list");
    assert_eq!(drafts.len(), 1);
    assert!(drafts[0].is_draft());
    assert_eq!(drafts[0].created_by, Actor::Cli);
    assert_eq!(drafts[0].totals.total.to_string(), "128000.00");
}

/// The help names the steps in the order they run: the bank last, so the
/// backup does not hold the movements downloaded after it.
#[test]
fn the_help_names_the_steps_in_order() {
    let dir = tempfile::tempdir().expect("temp dir");
    let help = splatno(
        &dir.path().join("splatno.db"),
        "2026-11-30",
        &["run-due", "--help"],
    );
    assert!(help.status.success(), "{help:?}");
    let text = stdout(&help);
    let steps = ["create drafts", "back up", "list overdue", "download"];
    let places = steps.map(|step| text.find(step).unwrap_or_else(|| panic!("{step}: {text}")));
    assert!(places.is_sorted(), "{text}");
}
