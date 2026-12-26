//! Partial contact updates (`service::contacts::patch_contact`).

mod common;

use chrono::{TimeZone, Utc};
use common::*;
use serde_json::json;
use splatno_core::domain::actor::Actor;
use splatno_core::domain::contact::{AddressPatch, ContactData, ContactPatch};
use splatno_core::error::IssueCode;
use splatno_core::service;

#[test]
fn patch_changes_only_given_fields() {
    let (mut db, customer) = ready_db();
    let patch = ContactPatch {
        address: Some(AddressPatch {
            street: Some("Nová 2".into()),
            ..AddressPatch::default()
        }),
        ..ContactPatch::default()
    };
    let patched =
        service::contacts::patch_contact(&mut db, Actor::Mcp, customer.id, patch).expect("patch");
    assert_eq!(patched.data.address.street, "Nová 2");
    assert_eq!(patched.data.address.city, customer.data.address.city);
    assert_eq!(patched.data.ico, customer.data.ico);
    assert_eq!(patched.data.name, customer.data.name);
}

#[test]
fn patch_is_validated() {
    let (mut db, customer) = ready_db();
    let patch = ContactPatch {
        ico: Some("12345678".into()),
        ..ContactPatch::default()
    };
    let err = service::contacts::patch_contact(&mut db, Actor::Mcp, customer.id, patch)
        .expect_err("bad checksum");
    assert_eq!(err.issues()[0].code, IssueCode::InvalidChecksum);
}

fn ares_contact(db: &mut splatno_core::Database) -> i64 {
    let data = ContactData {
        ares_snapshot: Some(json!({ "ico": CUSTOMER_ICO })),
        ares_fetched_at: Some(
            Utc.with_ymd_and_hms(2026, 11, 1, 8, 0, 0)
                .single()
                .expect("valid time"),
        ),
        ..demo_customer()
    };
    service::contacts::create_contact(db, Actor::Gui, data)
        .expect("contact")
        .id
}

#[test]
fn patch_of_identity_drops_ares_snapshot() {
    let (mut db, _) = ready_db();
    let id = ares_contact(&mut db);
    let patch = ContactPatch {
        name: Some("Jiná firma s.r.o.".into()),
        ..ContactPatch::default()
    };
    let patched = service::contacts::patch_contact(&mut db, Actor::Mcp, id, patch).expect("patch");
    assert_eq!(patched.data.ares_snapshot, None);
    assert_eq!(patched.data.ares_fetched_at, None);
}

#[test]
fn patch_of_email_keeps_ares_snapshot() {
    let (mut db, _) = ready_db();
    let id = ares_contact(&mut db);
    let patch = ContactPatch {
        email: Some("fakturace@example.com".into()),
        // Same name as stored: not a change.
        name: Some(demo_customer().name),
        ..ContactPatch::default()
    };
    let patched = service::contacts::patch_contact(&mut db, Actor::Mcp, id, patch).expect("patch");
    assert!(patched.data.ares_snapshot.is_some());
    assert_eq!(patched.data.email.as_deref(), Some("fakturace@example.com"));
}
