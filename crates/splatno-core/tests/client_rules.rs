//! Per-customer invoicing rules: due days counted from delivery, the send
//! deadline for last month's invoice, the e-mail note and the ISDOC file.

mod common;

use common::*;
use rusqlite::params;
use rust_decimal_macros::dec;
use splatno_core::domain::actor::Actor;
use splatno_core::domain::contact::ContactData;
use splatno_core::domain::invoice::{DraftInput, DraftPatch};
use splatno_core::money::Amount;
use splatno_core::service;
use splatno_core::service::overview::SendState;
use splatno_core::{Database, domain::contact::Contact};

/// A customer that pays 14 days after delivery and wants last month's
/// invoice by the 5th.
fn client_rules_customer(db: &mut Database) -> Contact {
    let data = ContactData {
        name: "Klient s.r.o.".into(),
        default_due_days: Some(14),
        due_from_delivery: true,
        send_by_day: Some(5),
        mileage_rate: Some(Amount::from_minor(400)),
        ..demo_customer()
    };
    service::contacts::create_contact(db, Actor::Gui, data).expect("contact")
}

fn draft_for(db: &mut Database, contact: &Contact) -> splatno_core::domain::invoice::Invoice {
    let input = DraftInput {
        contact_id: Some(contact.id),
        lines: vec![line("Analýza dat 12/2026", dec!(100), "350")],
        ..DraftInput::default()
    };
    service::invoices::create_draft(db, Actor::Gui, input, today()).expect("draft")
}

#[test]
fn contact_rules_are_stored_and_copied_into_drafts() {
    let (mut db, _) = ready_db();
    let contact = client_rules_customer(&mut db);
    assert!(contact.data.due_from_delivery);
    assert_eq!(contact.data.send_by_day, Some(5));
    assert_eq!(contact.data.mileage_rate, Some(Amount::from_minor(400)));

    let draft = draft_for(&mut db, &contact);
    assert!(draft.due_from_delivery);
    assert_eq!(draft.due_days, 14);

    let patched = service::invoices::update_draft(
        &mut db,
        Actor::Gui,
        draft.id,
        DraftPatch {
            due_from_delivery: Some(false),
            email_note: Some("  Datum cesty: 3. 12. 2026  ".into()),
            ..DraftPatch::default()
        },
        today(),
    )
    .expect("patch");
    assert!(!patched.due_from_delivery);
    assert_eq!(patched.email_note, "Datum cesty: 3. 12. 2026");
}

#[test]
fn picking_a_customer_later_brings_its_delivery_rule() {
    let (mut db, _) = ready_db();
    let contact = client_rules_customer(&mut db);
    let input = DraftInput {
        lines: vec![line("Analýza dat 12/2026", dec!(100), "350")],
        ..DraftInput::default()
    };
    let draft =
        service::invoices::create_draft(&mut db, Actor::Gui, input, today()).expect("draft");
    assert!(!draft.due_from_delivery);
    let patched = service::invoices::update_draft(
        &mut db,
        Actor::Gui,
        draft.id,
        DraftPatch {
            contact_id: Some(contact.id),
            ..DraftPatch::default()
        },
        today(),
    )
    .expect("patch");
    assert!(patched.due_from_delivery);
}

/// A draft made without a customer (the profile's 14 days), then `patch`
/// with a customer who has 30.
fn pick_customer_with_30_days(patch: DraftPatch) -> u32 {
    let (mut db, _) = ready_db();
    let data = ContactData {
        default_due_days: Some(30),
        ..demo_customer()
    };
    let contact = service::contacts::create_contact(&mut db, Actor::Gui, data).expect("contact");
    let draft =
        service::invoices::create_draft(&mut db, Actor::Gui, DraftInput::default(), today())
            .expect("draft");
    assert_eq!(draft.due_days, 14);
    let patch = DraftPatch {
        contact_id: Some(contact.id),
        ..patch
    };
    service::invoices::update_draft(&mut db, Actor::Gui, draft.id, patch, today())
        .expect("patch")
        .due_days
}

#[test]
fn picking_a_customer_later_brings_its_due_days() {
    assert_eq!(pick_customer_with_30_days(DraftPatch::default()), 30);
}

#[test]
fn due_days_in_the_same_patch_win_over_the_customers() {
    let patch = DraftPatch {
        due_days: Some(7),
        ..DraftPatch::default()
    };
    assert_eq!(pick_customer_with_30_days(patch), 7);
}

/// Naming the customer the draft already has is no change.
#[test]
fn the_same_customer_again_keeps_the_drafts_due_days() {
    let (mut db, _) = ready_db();
    let contact = client_rules_customer(&mut db);
    let draft = draft_for(&mut db, &contact);
    for (contact_id, due_days) in [(None, Some(60)), (Some(contact.id), None)] {
        let patch = DraftPatch {
            contact_id,
            due_days,
            ..DraftPatch::default()
        };
        let patched =
            service::invoices::update_draft(&mut db, Actor::Gui, draft.id, patch, today())
                .expect("patch");
        assert_eq!(patched.due_days, 60);
    }
}

#[test]
fn email_note_refuses_bidi_controls() {
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    let err = service::invoices::update_draft(
        &mut db,
        Actor::Gui,
        draft.id,
        DraftPatch {
            email_note: Some("a\u{202E}b".into()),
            ..DraftPatch::default()
        },
        today(),
    )
    .expect_err("refused");
    assert_eq!(err.code(), "validation_failed");
}

#[test]
fn delivery_moves_the_payment_due_date_for_such_customers() {
    let (mut db, _) = ready_db();
    let contact = client_rules_customer(&mut db);
    let draft = draft_for(&mut db, &contact);
    // Issued on the last day of the month, delivered on the 5th.
    let issued = service::issuing::issue_invoice(&mut db, Actor::Gui, draft.id, date(2026, 12, 31))
        .expect("issue");
    assert_eq!(issued.due_date, Some(date(2027, 1, 14)));

    let delivered = service::invoices::mark_delivered(
        &mut db,
        Actor::Cli,
        issued.id,
        date(2027, 1, 5),
        date(2027, 1, 5),
    )
    .expect("delivered");
    assert_eq!(delivered.delivered_on, Some(date(2027, 1, 5)));
    assert!(delivered.sent_at.is_some(), "delivery also marks it sent");
    assert_eq!(
        delivered.due_date,
        Some(date(2027, 1, 14)),
        "printed date stays"
    );
    assert_eq!(delivered.payment_due(), Some(date(2027, 1, 19)));

    // Not overdue on the printed date + 1, overdue after delivery + 14.
    let alerts = service::overview::payment_alerts(&mut db, date(2027, 1, 15)).expect("alerts");
    assert!(alerts.overdue.is_empty());
    let alerts = service::overview::payment_alerts(&mut db, date(2027, 1, 20)).expect("alerts");
    assert_eq!(alerts.overdue.len(), 1);
    assert_eq!(alerts.overdue[0].due_date, date(2027, 1, 19));
    let dashboard = service::overview::dashboard(&mut db, date(2027, 1, 20)).expect("dashboard");
    assert_eq!(dashboard.outstanding.overdue_count, 1);

    let reminder =
        service::documents::reminder_text(&mut db, issued.id, date(2027, 1, 20)).expect("text");
    assert!(reminder.body.contains("19. 1. 2027"), "{}", reminder.body);
}

#[test]
fn delivery_date_checks() {
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    let err = service::invoices::mark_delivered(&mut db, Actor::Gui, draft.id, today(), today())
        .expect_err("draft");
    assert_eq!(err.code(), "invoice_not_issued");

    let issued =
        service::issuing::issue_invoice(&mut db, Actor::Gui, draft.id, today()).expect("issue");
    let err = service::invoices::mark_delivered(
        &mut db,
        Actor::Gui,
        issued.id,
        date(2026, 11, 1),
        today(),
    )
    .expect_err("before issue");
    assert_eq!(err.code(), "validation_failed");
    let tomorrow = date(2026, 11, 3);
    let err = service::invoices::mark_delivered(&mut db, Actor::Gui, issued.id, tomorrow, today())
        .expect_err("in the future");
    assert_eq!(err.code(), "validation_failed");
    let err = service::invoices::mark_delivered(&mut db, Actor::Mcp, issued.id, today(), today())
        .expect_err("mcp");
    assert_eq!(err.code(), "gui_only");
}

#[test]
fn triggers_freeze_the_rules_of_an_issued_invoice() {
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    let conn = db.conn();
    let err = conn
        .execute(
            "UPDATE invoices SET delivered_on = '2026-11-02' WHERE id = ?1",
            params![draft.id.to_string()],
        )
        .expect_err("draft cannot be delivered");
    assert!(err.to_string().contains("invoice_not_issued"), "{err}");

    service::issuing::issue_invoice(&mut db, Actor::Gui, draft.id, today()).expect("issue");
    let conn = db.conn();
    let id = draft.id.to_string();
    for sql in [
        "UPDATE invoices SET due_from_delivery = 1 WHERE id = ?1",
        "UPDATE invoices SET email_note = 'x' WHERE id = ?1",
    ] {
        let err = conn.execute(sql, params![id]).expect_err("frozen");
        assert!(err.to_string().contains("invoice_locked"), "{sql}: {err}");
    }
    let changed = conn
        .execute(
            "UPDATE invoices SET delivered_on = '2026-11-03' WHERE id = ?1",
            params![id],
        )
        .expect("delivery may be recorded");
    assert_eq!(changed, 1);
}

#[test]
fn send_deadline_follows_the_invoice_for_last_month() {
    let (mut db, _) = ready_db();
    let contact = client_rules_customer(&mut db);
    let jan_3 = date(2027, 1, 3);

    let open = service::overview::payment_alerts(&mut db, jan_3)
        .expect("alerts")
        .send_deadlines;
    assert_eq!(open.len(), 1);
    assert_eq!((open[0].year, open[0].month), (2026, 12));
    assert_eq!(open[0].deadline, date(2027, 1, 5));
    assert_eq!(open[0].state, SendState::NotStarted);
    assert!(!open[0].late);

    let draft = draft_for(&mut db, &contact);
    let open = service::overview::dashboard(&mut db, jan_3)
        .expect("dashboard")
        .send_deadlines;
    assert_eq!(open[0].state, SendState::Draft);

    // Issued on the last day of December: counts for December.
    let issued = service::issuing::issue_invoice(&mut db, Actor::Gui, draft.id, date(2026, 12, 31))
        .expect("issue");
    let open = service::overview::dashboard(&mut db, date(2027, 1, 6))
        .expect("dashboard")
        .send_deadlines;
    assert_eq!(open[0].state, SendState::NotSent);
    assert!(open[0].late);

    service::invoices::mark_delivered(
        &mut db,
        Actor::Gui,
        issued.id,
        date(2027, 1, 6),
        date(2027, 1, 6),
    )
    .expect("delivered");
    let alerts = service::overview::payment_alerts(&mut db, date(2027, 1, 6)).expect("alerts");
    assert!(alerts.send_deadlines.is_empty());
}

#[test]
fn an_invoice_for_the_month_before_does_not_count() {
    let (mut db, _) = ready_db();
    let contact = client_rules_customer(&mut db);
    // November's invoice, issued on 1 December.
    let draft = draft_for(&mut db, &contact);
    let issued = service::issuing::issue_invoice(&mut db, Actor::Gui, draft.id, date(2026, 12, 1))
        .expect("issue");
    service::invoices::mark_delivered(
        &mut db,
        Actor::Gui,
        issued.id,
        date(2026, 12, 1),
        date(2026, 12, 1),
    )
    .expect("delivered");
    let open = service::overview::payment_alerts(&mut db, date(2027, 1, 2))
        .expect("alerts")
        .send_deadlines;
    assert_eq!(open.len(), 1, "December is still to be billed");
}

#[test]
fn email_text_carries_the_email_note() {
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    service::invoices::update_draft(
        &mut db,
        Actor::Gui,
        draft.id,
        DraftPatch {
            email_note: Some("Datum cesty: 3. 12. 2026\r\nÚčel cesty: školení".into()),
            ..DraftPatch::default()
        },
        today(),
    )
    .expect("patch");
    let issued =
        service::issuing::issue_invoice(&mut db, Actor::Gui, draft.id, today()).expect("issue");
    let email = service::documents::email_text(&mut db, issued.id).expect("email");
    assert!(
        email
            .body
            .contains("Datum cesty: 3. 12. 2026\nÚčel cesty: školení\n\nDěkuji"),
        "{}",
        email.body
    );
    // Duplicating does not carry the note over to next month's invoice.
    let copy = service::invoices::duplicate(&mut db, Actor::Gui, issued.id, today()).expect("copy");
    assert!(copy.email_note.is_empty());
}

#[test]
fn isdoc_holds_the_frozen_invoice() {
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    let err = service::documents::isdoc(&mut db, draft.id).expect_err("draft");
    assert_eq!(err.code(), "invoice_not_issued");

    let issued =
        service::issuing::issue_invoice(&mut db, Actor::Gui, draft.id, today()).expect("issue");
    let xml = service::documents::isdoc(&mut db, issued.id).expect("isdoc");
    let number = issued.number.clone().expect("number");
    assert!(xml.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>"));
    assert!(xml.contains("<Invoice xmlns=\"http://isdoc.cz/namespace/2013\" version=\"6.0.2\">"));
    assert!(xml.contains(&format!("<ID>{number}</ID>")), "{xml}");
    assert!(xml.contains("<VATApplicable>false</VATApplicable>"));
    assert!(xml.contains("<Name>Odběratel s.r.o.</Name>"));
    assert!(
        xml.contains("<PayableAmount>8500.00</PayableAmount>"),
        "{xml}"
    );
    assert!(xml.contains("<PaymentDueDate>2026-11-16</PaymentDueDate>"));
    assert!(xml.contains("<ID>1000000005</ID>"));
    assert!(xml.contains(&format!("<VariableSymbol>{number}</VariableSymbol>")));
    // The same frozen invoice always gives the same file.
    assert_eq!(
        xml,
        service::documents::isdoc(&mut db, issued.id).expect("again")
    );

    let dir = tempfile::tempdir().expect("dir");
    let dest = dir.path().join("faktura.isdoc");
    service::documents::export_isdoc(&mut db, Actor::Cli, issued.id, &dest, false).expect("export");
    assert_eq!(std::fs::read_to_string(&dest).expect("read"), xml);
    let err = service::documents::export_isdoc(&mut db, Actor::Cli, issued.id, &dest, false)
        .expect_err("exists");
    assert_eq!(err.code(), "file_exists");
    let err = service::documents::export_isdoc(&mut db, Actor::Mcp, issued.id, &dest, true)
        .expect_err("mcp");
    assert_eq!(err.code(), "gui_only");
    assert_eq!(
        service::documents::isdoc_file_name(
            "2026/1",
            splatno_core::domain::language::Language::Czech
        ),
        "faktura-2026-1.isdoc"
    );
}

#[test]
fn trip_expense_uses_the_contacts_mileage_rate() {
    use splatno_core::domain::expenses::Trip;
    use splatno_core::domain::language::Language;
    let (mut db, plain) = ready_db();
    let contact = client_rules_customer(&mut db);
    let trip = Trip {
        date: Some(date(2027, 1, 12)),
        route: "Brno – Praha".into(),
        purpose: "Školení".into(),
        km: dec!(200),
        approved_by: "Vedoucí".into(),
        notes: String::new(),
    };
    let expense = service::expenses::trip_expense(&mut db, contact.id, &trip, Language::Czech)
        .expect("expense");
    assert_eq!(expense.amount, Amount::from_minor(80_000));
    assert!(expense.email_block.contains("Počet ujetých km: 200"));

    let err = service::expenses::trip_expense(&mut db, plain.id, &trip, Language::Czech)
        .expect_err("no rate");
    assert_eq!(err.code(), "mileage_rate_missing");
}
