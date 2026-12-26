//! Invoice tags: managing the list, tagging drafts and issued invoices,
//! filtering, and what tags must never affect.

mod common;

use common::*;
use rusqlite::params;
use splatno_core::db::invoices::InvoiceFilter;
use splatno_core::domain::actor::Actor;
use splatno_core::domain::pending::PendingState;
use splatno_core::domain::tag::{Tag, TagColor, TagData, TagIcon};
use splatno_core::service::{approvals, issuing, queries, tags};
use splatno_core::{Database, Error, db, service};

fn data(name: &str) -> TagData {
    TagData {
        name: name.into(),
        icon: TagIcon::Buildings,
        color: TagColor::Teal,
    }
}

fn new_tag(db: &mut Database, name: &str) -> Tag {
    tags::create_tag(db, Actor::Gui, data(name)).expect("tag")
}

fn names(tags: &[Tag]) -> Vec<&str> {
    tags.iter().map(|t| t.data.name.as_str()).collect()
}

fn list_with_tag(db: &mut Database, tag_id: i64) -> Vec<uuid::Uuid> {
    let filter = InvoiceFilter {
        tag_id: Some(tag_id),
        limit: 100,
        ..InvoiceFilter::default()
    };
    queries::invoice_summaries(db, &filter, today())
        .expect("list")
        .iter()
        .map(|row| row.id)
        .collect()
}

#[test]
fn create_tag_normalizes_and_audits() {
    let (mut db, _) = ready_db();
    let tag = new_tag(&mut db, "  Acme   s.r.o. ");
    assert_eq!(tag.data.name, "Acme s.r.o.");
    assert_eq!(tag.data.icon, TagIcon::Buildings);
    assert_eq!(tag.data.color, TagColor::Teal);
    let audit = db::audit::for_entity(db.conn(), "tag", &tag.id.to_string()).expect("audit");
    assert_eq!(audit.len(), 1);
    assert_eq!(audit[0].action, "create");
}

#[test]
fn tag_names_are_unique_regardless_of_case() {
    let (mut db, _) = ready_db();
    new_tag(&mut db, "Škoda");
    let err = tags::create_tag(&mut db, Actor::Gui, data("ŠKODA")).expect_err("taken");
    assert_eq!(err.code(), "tag_name_taken");
}

#[test]
fn renaming_a_tag_to_its_own_name_in_other_case_is_allowed() {
    let (mut db, _) = ready_db();
    let tag = new_tag(&mut db, "acme");
    let renamed = tags::update_tag(&mut db, Actor::Gui, tag.id, data("ACME")).expect("rename");
    assert_eq!(renamed.data.name, "ACME");
}

#[test]
fn renaming_onto_another_tag_is_refused() {
    let (mut db, _) = ready_db();
    new_tag(&mut db, "Acme");
    let other = new_tag(&mut db, "Beta");
    let err = tags::update_tag(&mut db, Actor::Gui, other.id, data("acme")).expect_err("taken");
    assert_eq!(err.code(), "tag_name_taken");
}

#[test]
fn invalid_tag_name_is_a_validation_error() {
    let (mut db, _) = ready_db();
    let err = tags::create_tag(&mut db, Actor::Gui, data("a\u{202E}b")).expect_err("bidi");
    assert_eq!(err.code(), "validation_failed");
    assert_eq!(err.issues()[0].field, "tag.name");
}

#[test]
fn mcp_may_not_manage_tags() {
    let (mut db, _) = ready_db();
    let err = tags::create_tag(&mut db, Actor::Mcp, data("AI")).expect_err("mcp");
    assert!(matches!(err, Error::GuiOnly { .. }));
    let tag = new_tag(&mut db, "Acme");
    let err = tags::update_tag(&mut db, Actor::Mcp, tag.id, data("X")).expect_err("mcp");
    assert!(matches!(err, Error::GuiOnly { .. }));
    let err = tags::delete_tag(&mut db, Actor::Mcp, tag.id).expect_err("mcp");
    assert!(matches!(err, Error::GuiOnly { .. }));
}

#[test]
fn cli_may_manage_tags() {
    let (mut db, _) = ready_db();
    let tag = tags::create_tag(&mut db, Actor::Cli, data("Acme")).expect("cli");
    tags::delete_tag(&mut db, Actor::Cli, tag.id).expect("cli delete");
}

#[test]
fn set_invoice_tags_replaces_dedupes_and_audits() {
    let (mut db, customer) = ready_db();
    let a = new_tag(&mut db, "Beta");
    let b = new_tag(&mut db, "Acme");
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    let set =
        tags::set_invoice_tags(&mut db, Actor::Mcp, draft.id, &[a.id, b.id, a.id]).expect("set");
    assert_eq!(names(&set), ["Acme", "Beta"]);
    let set = tags::set_invoice_tags(&mut db, Actor::Gui, draft.id, &[a.id]).expect("set");
    assert_eq!(names(&set), ["Beta"]);
    let detail = queries::invoice_detail(&mut db, draft.id, today()).expect("detail");
    assert_eq!(names(&detail.tags), ["Beta"]);
    let audit = db::audit::for_entity(db.conn(), "invoice", &draft.id.to_string()).expect("audit");
    assert_eq!(audit.iter().filter(|e| e.action == "set_tags").count(), 2);
}

#[test]
fn set_invoice_tags_does_not_bump_the_draft_revision() {
    let (mut db, customer) = ready_db();
    let tag = new_tag(&mut db, "Acme");
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    tags::set_invoice_tags(&mut db, Actor::Gui, draft.id, &[tag.id]).expect("set");
    let after = queries::invoice_detail(&mut db, draft.id, today()).expect("detail");
    assert_eq!(after.invoice.revision, draft.revision);
}

#[test]
fn tagging_keeps_an_open_approval_request_valid() {
    let (mut db, customer) = ready_db();
    let tag = new_tag(&mut db, "Acme");
    let draft = demo_draft(&mut db, Actor::Mcp, &customer);
    let request = approvals::request_issue(&mut db, Actor::Mcp, draft.id, today()).expect("req");
    tags::set_invoice_tags(&mut db, Actor::Gui, draft.id, &[tag.id]).expect("set");
    let approved = approvals::approve(&mut db, Actor::Gui, request.id, today()).expect("approve");
    assert_eq!(approved.state, PendingState::Approved);
}

#[test]
fn issued_invoices_can_be_tagged_and_stay_frozen() {
    let (mut db, customer) = ready_db();
    let tag = new_tag(&mut db, "Acme");
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    let issued = issuing::issue_invoice(&mut db, Actor::Gui, draft.id, today()).expect("issue");
    let set = tags::set_invoice_tags(&mut db, Actor::Gui, issued.id, &[tag.id]).expect("tag");
    assert_eq!(names(&set), ["Acme"]);
    tags::update_tag(&mut db, Actor::Gui, tag.id, data("Acme a.s.")).expect("rename");
    tags::delete_tag(&mut db, Actor::Gui, tag.id).expect("delete");
    let after = db::invoices::get(db.conn(), issued.id)
        .expect("get")
        .expect("exists");
    assert_eq!(after, issued);
}

#[test]
fn unknown_tag_or_invoice_is_not_found() {
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    let err = tags::set_invoice_tags(&mut db, Actor::Gui, draft.id, &[999]).expect_err("tag");
    assert!(matches!(err, Error::NotFound { entity: "tag", .. }));
    let tag = new_tag(&mut db, "Acme");
    let err = tags::set_invoice_tags(&mut db, Actor::Gui, uuid::Uuid::nil(), &[tag.id])
        .expect_err("invoice");
    assert!(matches!(
        err,
        Error::NotFound {
            entity: "invoice",
            ..
        }
    ));
}

#[test]
fn too_many_tags_on_one_invoice_are_refused() {
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    let ids: Vec<i64> = (0..4)
        .map(|i| new_tag(&mut db, &format!("T{i}")).id)
        .collect();
    let err = tags::set_invoice_tags(&mut db, Actor::Gui, draft.id, &ids).expect_err("cap");
    assert_eq!(err.issues()[0].field, "invoice.tags");
    tags::set_invoice_tags(&mut db, Actor::Gui, draft.id, &ids[..3]).expect("three fit");
}

#[test]
fn database_refuses_a_fourth_tag_on_one_invoice() {
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    let ids: Vec<i64> = (0..4)
        .map(|i| new_tag(&mut db, &format!("T{i}")).id)
        .collect();
    tags::set_invoice_tags(&mut db, Actor::Gui, draft.id, &ids[..3]).expect("three");
    let err = db
        .conn()
        .execute(
            "INSERT INTO invoice_tags (invoice_id, tag_id) VALUES (?1, ?2)",
            params![draft.id.to_string(), ids[3]],
        )
        .expect_err("fourth");
    assert!(err.to_string().contains("too_many_tags"), "{err}");
}

#[test]
fn list_filters_by_tag_and_carries_tags() {
    let (mut db, customer) = ready_db();
    let acme = new_tag(&mut db, "Acme");
    let beta = new_tag(&mut db, "Beta");
    let first = demo_draft(&mut db, Actor::Gui, &customer);
    let second = demo_draft(&mut db, Actor::Gui, &customer);
    demo_draft(&mut db, Actor::Gui, &customer);
    tags::set_invoice_tags(&mut db, Actor::Gui, first.id, &[acme.id, beta.id]).expect("set");
    tags::set_invoice_tags(&mut db, Actor::Gui, second.id, &[beta.id]).expect("set");

    assert_eq!(list_with_tag(&mut db, acme.id), [first.id]);
    let mut with_beta = list_with_tag(&mut db, beta.id);
    with_beta.sort();
    let mut expected = vec![first.id, second.id];
    expected.sort();
    assert_eq!(with_beta, expected);

    let all = queries::invoice_summaries(
        &mut db,
        &InvoiceFilter {
            limit: 100,
            ..InvoiceFilter::default()
        },
        today(),
    )
    .expect("all");
    assert_eq!(all.len(), 3);
    let row = all.iter().find(|r| r.id == first.id).expect("row");
    assert_eq!(names(&row.tags), ["Acme", "Beta"]);
}

#[test]
fn list_tags_counts_invoices() {
    let (mut db, customer) = ready_db();
    let acme = new_tag(&mut db, "Acme");
    new_tag(&mut db, "Beta");
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    tags::set_invoice_tags(&mut db, Actor::Gui, draft.id, &[acme.id]).expect("set");
    let usage = tags::list_tags(&mut db).expect("list");
    let counts: Vec<(&str, u32)> = usage
        .iter()
        .map(|u| (u.tag.data.name.as_str(), u.invoice_count))
        .collect();
    assert_eq!(counts, [("Acme", 1), ("Beta", 0)]);
}

#[test]
fn deleting_a_tag_untags_invoices() {
    let (mut db, customer) = ready_db();
    let tag = new_tag(&mut db, "Acme");
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    tags::set_invoice_tags(&mut db, Actor::Gui, draft.id, &[tag.id]).expect("set");
    tags::delete_tag(&mut db, Actor::Gui, tag.id).expect("delete");
    let detail = queries::invoice_detail(&mut db, draft.id, today()).expect("detail");
    assert!(detail.tags.is_empty());
    let audit = db::audit::for_entity(db.conn(), "tag", &tag.id.to_string()).expect("audit");
    assert_eq!(audit.last().expect("entry").action, "delete");
}

#[test]
fn deleting_a_draft_removes_its_tag_pairings() {
    let (mut db, customer) = ready_db();
    let tag = new_tag(&mut db, "Acme");
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    tags::set_invoice_tags(&mut db, Actor::Gui, draft.id, &[tag.id]).expect("set");
    service::invoices::delete_draft(&mut db, Actor::Gui, draft.id).expect("delete");
    let usage = tags::list_tags(&mut db).expect("list");
    assert_eq!(usage[0].invoice_count, 0);
}

#[test]
fn duplicate_copies_tags() {
    let (mut db, customer) = ready_db();
    let tag = new_tag(&mut db, "Acme");
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    tags::set_invoice_tags(&mut db, Actor::Gui, draft.id, &[tag.id]).expect("set");
    let copy =
        service::invoices::duplicate(&mut db, Actor::Gui, draft.id, today()).expect("duplicate");
    let detail = queries::invoice_detail(&mut db, copy.id, today()).expect("detail");
    assert_eq!(names(&detail.tags), ["Acme"]);
}

#[test]
fn database_refuses_unknown_colour_and_malformed_icon() {
    let (db, _) = ready_db();
    let insert = |icon: &str, color: &str| {
        db.conn().execute(
            "INSERT INTO tags (name, icon, color, created_at, updated_at)
             VALUES ('X', ?1, ?2, '2026-11-02T00:00:00Z', '2026-11-02T00:00:00Z')",
            params![icon, color],
        )
    };
    assert!(insert("tag", "magenta").is_err());
    assert!(insert("Tag!", "blue").is_err());
    assert!(insert("tag", "blue").is_ok());
}

#[test]
fn unknown_icon_from_a_newer_build_reads_as_the_plain_tag() {
    let (mut db, _) = ready_db();
    db.conn()
        .execute(
            "INSERT INTO tags (name, icon, color, created_at, updated_at)
             VALUES ('Future', 'hologram', 'blue', '2026-11-02T00:00:00Z',
                     '2026-11-02T00:00:00Z')",
            [],
        )
        .expect("insert");
    let usage = tags::list_tags(&mut db).expect("list");
    assert_eq!(usage[0].tag.data.icon, TagIcon::Tag);
}

#[test]
fn export_includes_tags_and_pairings() {
    let (mut db, customer) = ready_db();
    let tag = new_tag(&mut db, "Acme");
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    tags::set_invoice_tags(&mut db, Actor::Gui, draft.id, &[tag.id]).expect("set");
    let parent = tempfile::tempdir().expect("tempdir");
    let now = chrono::DateTime::parse_from_rfc3339("2026-11-02T22:00:00Z")
        .expect("time")
        .to_utc();
    let report =
        splatno_core::export::export_all(&mut db, Actor::Gui, parent.path(), now).expect("export");
    let json = std::fs::read_to_string(report.path.join("splatno-export.json")).expect("read");
    let value: serde_json::Value = serde_json::from_str(&json).expect("json");
    assert_eq!(value["tags"][0]["name"], "Acme");
    assert_eq!(value["invoice_tags"][0]["tag_id"], tag.id);
    assert_eq!(value["invoice_tags"][0]["invoice_id"], draft.id.to_string());
}

#[test]
fn setting_the_same_tags_again_writes_no_audit_entry() {
    let (mut db, customer) = ready_db();
    let tag = new_tag(&mut db, "Acme");
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    tags::set_invoice_tags(&mut db, Actor::Gui, draft.id, &[tag.id]).expect("set");
    tags::set_invoice_tags(&mut db, Actor::Gui, draft.id, &[tag.id, tag.id]).expect("again");
    let audit = db::audit::for_entity(db.conn(), "invoice", &draft.id.to_string()).expect("audit");
    assert_eq!(audit.iter().filter(|e| e.action == "set_tags").count(), 1);
}
