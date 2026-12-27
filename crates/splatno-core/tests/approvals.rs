//! Pending actions: an AI requests, only the GUI decides.

mod common;

use common::*;
use rust_decimal_macros::dec;
use splatno_core::domain::actor::Actor;
use splatno_core::domain::invoice::{ClearableField, DraftPatch, InvoiceStatus};
use splatno_core::domain::pending::PendingState;
use splatno_core::service::approvals;
use splatno_core::{db, service};

#[test]
fn ai_request_is_issued_on_approval() {
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Mcp, &customer);
    let request =
        approvals::request_issue(&mut db, Actor::Mcp, draft.id, today()).expect("request");
    assert_eq!(request.state, PendingState::Pending);

    let err = approvals::approve(&mut db, Actor::Mcp, request.id, today()).expect_err("mcp");
    assert_eq!(err.code(), "gui_only");

    let approved = approvals::approve(&mut db, Actor::Gui, request.id, today()).expect("approve");
    assert_eq!(approved.state, PendingState::Approved);
    let invoice = db::invoices::get(db.conn(), draft.id)
        .expect("get")
        .expect("exists");
    assert_eq!(invoice.status, InvoiceStatus::Issued);
    assert_eq!(invoice.created_by, Actor::Mcp);

    let again = approvals::approve(&mut db, Actor::Gui, request.id, today()).expect_err("twice");
    assert_eq!(again.code(), "pending_action_decided");
}

#[test]
fn repeated_request_is_idempotent() {
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Mcp, &customer);
    let first = approvals::request_issue(&mut db, Actor::Mcp, draft.id, today()).expect("first");
    let second = approvals::request_issue(&mut db, Actor::Mcp, draft.id, today()).expect("second");
    assert_eq!(first.id, second.id);
}

#[test]
fn edited_draft_cannot_be_approved_blindly() {
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Mcp, &customer);
    let request =
        approvals::request_issue(&mut db, Actor::Mcp, draft.id, today()).expect("request");
    let patch = DraftPatch {
        lines: Some(vec![line("Jiná práce", dec!(100), "1000")]),
        ..DraftPatch::default()
    };
    service::invoices::update_draft(&mut db, Actor::Mcp, draft.id, patch, today()).expect("edit");

    let err = approvals::approve(&mut db, Actor::Gui, request.id, today()).expect_err("stale");
    assert_eq!(err.code(), "draft_changed_since_request");

    // A new request supersedes the stale one.
    let fresh = approvals::request_issue(&mut db, Actor::Mcp, draft.id, today()).expect("fresh");
    assert_ne!(fresh.id, request.id);
    let old = db::pending::get(db.conn(), request.id)
        .expect("get")
        .expect("exists");
    assert_eq!(old.state, PendingState::Rejected);
    assert_eq!(
        old.decision_reason.as_deref(),
        Some(approvals::SUPERSEDED_REASON)
    );
    approvals::approve(&mut db, Actor::Gui, fresh.id, today()).expect("approve fresh");
}

#[test]
fn clearing_a_date_makes_the_request_stale() {
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Mcp, &customer);
    let dated = DraftPatch {
        issue_date: Some(date(2026, 10, 1)),
        ..DraftPatch::default()
    };
    service::invoices::update_draft(&mut db, Actor::Mcp, draft.id, dated, today()).expect("date");
    let request =
        approvals::request_issue(&mut db, Actor::Mcp, draft.id, today()).expect("request");
    let cleared = DraftPatch {
        clear: vec![ClearableField::IssueDate],
        ..DraftPatch::default()
    };
    service::invoices::update_draft(&mut db, Actor::Gui, draft.id, cleared, today())
        .expect("clear");

    let err = approvals::approve(&mut db, Actor::Gui, request.id, today()).expect_err("stale");
    assert_eq!(err.code(), "draft_changed_since_request");
    // Not only the revision: the pinned content differs too.
    let fresh = approvals::request_issue(&mut db, Actor::Mcp, draft.id, today()).expect("fresh");
    assert_ne!(fresh.draft_sha256, request.draft_sha256);
}

#[test]
fn rejection_reason_is_readable() {
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Mcp, &customer);
    let request =
        approvals::request_issue(&mut db, Actor::Mcp, draft.id, today()).expect("request");
    approvals::reject(&mut db, Actor::Gui, request.id, " Wrong client ").expect("reject");
    let history = db::pending::for_invoice(db.conn(), draft.id).expect("history");
    assert_eq!(history[0].decision_reason.as_deref(), Some("Wrong client"));
    let invoice = db::invoices::get(db.conn(), draft.id)
        .expect("get")
        .expect("exists");
    assert!(invoice.is_draft());
}

#[test]
fn failed_approval_keeps_request_pending() {
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Mcp, &customer);
    // The profile is incomplete already when the AI asks.
    let mut profile = demo_profile();
    profile.ico = None;
    service::profile::save_profile(&mut db, Actor::Gui, profile).expect("break profile");
    let request =
        approvals::request_issue(&mut db, Actor::Mcp, draft.id, today()).expect("request");

    let err = approvals::approve(&mut db, Actor::Gui, request.id, today()).expect_err("invalid");
    assert_eq!(err.code(), "validation_failed");
    let still = db::pending::get(db.conn(), request.id)
        .expect("get")
        .expect("exists");
    assert_eq!(still.state, PendingState::Pending);
}

#[test]
fn draft_with_open_request_cannot_be_deleted() {
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Mcp, &customer);
    approvals::request_issue(&mut db, Actor::Mcp, draft.id, today()).expect("request");
    let err = service::invoices::delete_draft(&mut db, Actor::Gui, draft.id).expect_err("open");
    assert_eq!(err.code(), "pending_action_open");
}

#[test]
fn contact_edit_after_request_blocks_approval() {
    // Regression for the approval TOCTOU from the security review: the
    // customer is snapshotted from the contacts table, outside the draft row.
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Mcp, &customer);
    let request =
        approvals::request_issue(&mut db, Actor::Mcp, draft.id, today()).expect("request");
    let mut changed = demo_customer();
    changed.name = "Attacker Ltd".into();
    service::contacts::update_contact(&mut db, Actor::Mcp, customer.id, changed).expect("edit");

    let err = approvals::approve(&mut db, Actor::Gui, request.id, today()).expect_err("stale");
    assert_eq!(err.code(), "draft_changed_since_request");
    let invoice = db::invoices::get(db.conn(), draft.id)
        .expect("get")
        .expect("exists");
    assert!(invoice.is_draft());
}

#[test]
fn bank_account_change_after_request_blocks_approval() {
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Mcp, &customer);
    let request =
        approvals::request_issue(&mut db, Actor::Mcp, draft.id, today()).expect("request");
    let mut other = demo_account();
    other.account_number = "19-2000145399".into();
    service::profile::add_bank_account(&mut db, Actor::Gui, other).expect("new default");

    let err = approvals::approve(&mut db, Actor::Gui, request.id, today()).expect_err("stale");
    assert_eq!(err.code(), "draft_changed_since_request");
}

#[test]
fn request_records_a_sha256_fingerprint() {
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Mcp, &customer);
    let request =
        approvals::request_issue(&mut db, Actor::Mcp, draft.id, today()).expect("request");
    assert_eq!(request.draft_sha256.len(), 64);
    assert!(request.draft_sha256.chars().all(|c| c.is_ascii_hexdigit()));
}
