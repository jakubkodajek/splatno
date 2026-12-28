//! Regressions around issuing: open approval requests, a VAT mode switch with
//! drafts waiting, send deadlines of paid invoices, and unreadable text.

mod common;

use common::*;
use rust_decimal_macros::dec;
use splatno_core::domain::actor::Actor;
use splatno_core::domain::contact::ContactData;
use splatno_core::domain::invoice::{DraftInput, DraftPatch, Invoice, InvoiceStatus, LineInput};
use splatno_core::domain::pending::PendingState;
use splatno_core::domain::profile::VatModeChange;
use splatno_core::domain::vat::{VatMode, VatRate};
use splatno_core::money::Amount;
use splatno_core::service::{approvals, queries};
use splatno_core::{Database, db, service};

fn audit_actions(db: &Database, entity: &str, id: &str) -> Vec<String> {
    db::audit::for_entity(db.conn(), entity, id)
        .expect("audit")
        .into_iter()
        .map(|entry| entry.action)
        .collect()
}

// --- issuing directly while a request is open ---------------------------------

#[test]
fn issuing_directly_closes_the_open_request() {
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Mcp, &customer);
    let request =
        approvals::request_issue(&mut db, Actor::Mcp, draft.id, today()).expect("request");

    service::issuing::issue_invoice(&mut db, Actor::Gui, draft.id, today()).expect("issue");

    let closed = db::pending::get(db.conn(), request.id)
        .expect("get")
        .expect("exists");
    assert_eq!(closed.state, PendingState::Rejected);
    assert_eq!(
        closed.decision_reason.as_deref(),
        Some("superseded_by_direct_issue")
    );
    let board = service::overview::dashboard(&mut db, today()).expect("dashboard");
    assert_eq!(board.pending_approvals, 0);
    assert!(
        queries::pending_approvals(&mut db, today())
            .expect("approvals")
            .is_empty()
    );
    assert_eq!(
        audit_actions(&db, "pending_action", &request.id.to_string()),
        ["request_issue", "supersede"]
    );
}

#[test]
fn a_failed_issue_leaves_the_request_open() {
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Mcp, &customer);
    let request =
        approvals::request_issue(&mut db, Actor::Mcp, draft.id, today()).expect("request");
    let mut profile = demo_profile();
    profile.ico = None;
    service::profile::save_profile(&mut db, Actor::Gui, profile).expect("profile");
    service::issuing::issue_invoice(&mut db, Actor::Gui, draft.id, today()).expect_err("no IČO");
    let still = db::pending::get(db.conn(), request.id)
        .expect("get")
        .expect("exists");
    assert_eq!(still.state, PendingState::Pending);
}

#[test]
fn a_newer_request_records_what_it_replaced() {
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Mcp, &customer);
    let first = approvals::request_issue(&mut db, Actor::Mcp, draft.id, today()).expect("first");
    let patch = DraftPatch {
        note: Some("Změna".into()),
        ..DraftPatch::default()
    };
    service::invoices::update_draft(&mut db, Actor::Mcp, draft.id, patch, today()).expect("edit");
    approvals::request_issue(&mut db, Actor::Mcp, draft.id, today()).expect("second");
    assert_eq!(
        audit_actions(&db, "pending_action", &first.id.to_string()),
        ["request_issue", "supersede"]
    );
}

#[test]
fn a_rejection_reason_is_checked_like_other_text() {
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Mcp, &customer);
    let request =
        approvals::request_issue(&mut db, Actor::Mcp, draft.id, today()).expect("request");
    for (reason, code) in [
        ("a\u{202E}b".to_owned(), "invalid_format"),
        ("a\u{0007}b".to_owned(), "invalid_format"),
        ("x".repeat(500_000), "out_of_range"),
    ] {
        let err = approvals::reject(&mut db, Actor::Gui, request.id, &reason).expect_err(code);
        assert_eq!(
            err.to_string(),
            format!("validation failed: reason ({code})")
        );
    }
    // The AI reads it, nothing prints it: an emoji and two lines are fine.
    approvals::reject(&mut db, Actor::Gui, request.id, "Ne 🙂\nšpatný klient").expect("reject");
}

// --- from VAT payer to non-payer ----------------------------------------------

fn set_mode(db: &mut Database, mode: VatMode, from: chrono::NaiveDate) {
    let change = VatModeChange {
        mode,
        effective_from: from,
    };
    service::profile::set_vat_mode(db, Actor::Gui, change).expect("mode");
}

fn taxed_line() -> LineInput {
    let mut item = line("Práce", dec!(10), "1000");
    item.vat_rate = VatRate::new(dec!(21));
    item
}

/// A payer's draft of 10 000 + 21 % VAT, then a switch to non-payer.
fn payer_draft_after_switch(also_issue: bool) -> (Database, Invoice) {
    let (mut db, customer) = ready_db();
    set_mode(&mut db, VatMode::Payer, date(2026, 1, 1));
    let input = DraftInput {
        contact_id: Some(customer.id),
        lines: vec![taxed_line()],
        ..DraftInput::default()
    };
    let mut invoice =
        service::invoices::create_draft(&mut db, Actor::Gui, input, today()).expect("draft");
    assert_eq!(invoice.totals.total, Amount::from_minor(1_210_000));
    if also_issue {
        invoice = service::issuing::issue_invoice(&mut db, Actor::Gui, invoice.id, today())
            .expect("issue");
    }
    set_mode(&mut db, VatMode::NonPayer, date(2026, 11, 3));
    (db, invoice)
}

fn assert_no_vat(invoice: &Invoice) {
    assert!(invoice.lines.iter().all(|l| l.vat_rate.is_none()));
    assert_eq!(invoice.totals.vat, Amount::ZERO);
    assert_eq!(invoice.totals.total, Amount::from_minor(1_000_000));
}

fn stored(db: &Database, id: uuid::Uuid) -> Invoice {
    db::invoices::get(db.conn(), id)
        .expect("get")
        .expect("exists")
}

#[test]
fn a_payer_draft_can_be_saved_after_the_switch() {
    let after = date(2026, 11, 4);
    for lines in [Some(vec![taxed_line()]), None] {
        let (mut db, draft) = payer_draft_after_switch(false);
        let patch = DraftPatch {
            note: Some("Děkuji".into()),
            lines,
            ..DraftPatch::default()
        };
        let saved = service::invoices::update_draft(&mut db, Actor::Gui, draft.id, patch, after)
            .expect("save");
        assert_no_vat(&saved);
        assert_no_vat(&stored(&db, draft.id));

        // Once the old rates are gone, a new one is refused as ever.
        let patch = DraftPatch {
            lines: Some(vec![taxed_line()]),
            ..DraftPatch::default()
        };
        let err = service::invoices::update_draft(&mut db, Actor::Mcp, draft.id, patch, after)
            .expect_err("a non-payer adds VAT");
        assert_eq!(err.issues()[0].code.as_str(), "not_allowed_for_vat_mode");
    }
}

/// What the editor, the list and the preview show is what gets issued.
#[test]
fn a_payer_draft_can_be_issued_after_the_switch() {
    let after = date(2026, 11, 4);
    let (mut db, draft) = payer_draft_after_switch(false);
    let detail = queries::invoice_detail(&mut db, draft.id, after).expect("detail");
    assert!(!detail.charges_vat);
    assert_no_vat(&detail.invoice);
    let list = queries::invoice_summaries(
        &mut db,
        &db::invoices::InvoiceFilter {
            limit: 10,
            ..Default::default()
        },
        after,
    )
    .expect("list");
    assert_eq!(list[0].total, Amount::from_minor(1_000_000));
    service::documents::render_preview(&mut db, draft.id, after).expect("preview");

    let issued =
        service::issuing::issue_invoice(&mut db, Actor::Gui, draft.id, after).expect("issue");
    assert_eq!(issued.status, InvoiceStatus::Issued);
    assert_no_vat(&issued);
    assert_eq!(stored(&db, draft.id), issued);
    assert_eq!(issued.supplier.map(|s| s.vat_mode), Some(VatMode::NonPayer));
}

/// With the old VAT the total is over the QR Platba limit, without it under:
/// a request is judged by the total that would be issued.
#[test]
fn a_request_after_the_switch_ignores_the_old_vat() {
    let (mut db, customer) = ready_db();
    set_mode(&mut db, VatMode::Payer, date(2026, 1, 1));
    let mut item = line("Práce", dec!(1), "9000000");
    item.vat_rate = VatRate::new(dec!(21));
    let input = DraftInput {
        contact_id: Some(customer.id),
        lines: vec![item],
        ..DraftInput::default()
    };
    let draft =
        service::invoices::create_draft(&mut db, Actor::Gui, input, today()).expect("draft");
    let err = service::approvals::request_issue(&mut db, Actor::Mcp, draft.id, today())
        .expect_err("too much with VAT");
    assert_eq!(err.issues()[0].code.as_str(), "qr_amount_too_large");

    set_mode(&mut db, VatMode::NonPayer, date(2026, 11, 3));
    let after = date(2026, 11, 4);
    let request =
        service::approvals::request_issue(&mut db, Actor::Mcp, draft.id, after).expect("request");
    service::approvals::approve(&mut db, Actor::Gui, request.id, after).expect("approve");
    let issued = stored(&db, draft.id);
    assert_eq!(issued.totals.total, Amount::from_minor(900_000_000));
}

#[test]
fn a_draft_dated_before_the_switch_keeps_its_vat() {
    let (mut db, draft) = payer_draft_after_switch(false);
    let patch = DraftPatch {
        issue_date: Some(date(2026, 11, 2)),
        lines: Some(vec![taxed_line()]),
        ..DraftPatch::default()
    };
    let after = date(2026, 11, 4);
    let saved =
        service::invoices::update_draft(&mut db, Actor::Gui, draft.id, patch, after).expect("save");
    assert_eq!(saved.totals.vat, Amount::from_minor(210_000));
}

#[test]
fn a_payer_invoice_is_duplicated_as_a_non_payer_draft() {
    let after = date(2026, 11, 4);
    let (mut db, issued) = payer_draft_after_switch(true);
    let copy =
        service::invoices::duplicate(&mut db, Actor::Gui, issued.id, after).expect("duplicate");
    assert_no_vat(&copy);
    let copy = service::issuing::issue_invoice(&mut db, Actor::Gui, copy.id, after).expect("issue");
    assert_no_vat(&copy);
    // The original is frozen as it was.
    assert_eq!(stored(&db, issued.id), issued);
}

// --- send deadlines -----------------------------------------------------------

#[test]
fn a_paid_invoice_is_not_late_to_send() {
    let (mut db, _) = ready_db();
    let customer = ContactData {
        send_by_day: Some(5),
        ..demo_customer()
    };
    let customer =
        service::contacts::create_contact(&mut db, Actor::Gui, customer).expect("contact");
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    service::issuing::issue_invoice(&mut db, Actor::Gui, draft.id, today()).expect("issue");
    let later = date(2026, 11, 20);
    let open = service::overview::payment_alerts(&mut db, later).expect("alerts");
    assert_eq!(open.send_deadlines.len(), 1, "issued only: still to send");

    service::invoices::mark_paid(&mut db, Actor::Gui, draft.id, date(2026, 11, 4), later)
        .expect("paid");
    let open = service::overview::payment_alerts(&mut db, later).expect("alerts");
    assert_eq!(open.send_deadlines, []);
}

// --- names nobody can see -------------------------------------------------------

#[test]
fn an_invisible_name_is_no_name() {
    let (mut db, customer) = ready_db();
    for name in [
        "\u{200B}",
        "\u{FEFF}",
        "\u{061C}",
        "\u{00AD}",
        "\u{200E}x",
        "\u{E0041}",
    ] {
        let data = ContactData {
            name: name.into(),
            ..demo_customer()
        };
        let err = service::contacts::create_contact(&mut db, Actor::Mcp, data)
            .expect_err("invisible name");
        assert_eq!(err.issues()[0].field, "contact.name", "{name:?}");
    }

    // Stored before the check existed: issuing still asks for the name.
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    for name in ["\u{200B}", "\u{00AD}", "\u{E0041}"] {
        db.conn()
            .execute("UPDATE contacts SET name = ?1", [name])
            .expect("old data");
        let stored = service::queries::contact(&mut db, customer.id).expect("still loads");
        assert_eq!(stored.data.name, name);
        let err = service::issuing::issue_invoice(&mut db, Actor::Gui, draft.id, today())
            .expect_err("no visible name");
        assert_eq!(
            err.to_string(),
            "validation failed: customer.name (required)"
        );
    }
}
