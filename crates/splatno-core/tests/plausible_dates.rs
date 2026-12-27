//! The technical bound on issue and supply dates: years 2000 to 2100.

mod common;

use chrono::NaiveDate;
use common::*;
use rusqlite::params;
use splatno_core::domain::actor::Actor;
use splatno_core::domain::invoice::{DraftInput, DraftPatch};
use splatno_core::service;

const ACTORS: [Actor; 3] = [Actor::Gui, Actor::Cli, Actor::Mcp];

fn dated(issue: Option<NaiveDate>, supply: Option<NaiveDate>) -> DraftInput {
    DraftInput {
        issue_date: issue,
        taxable_supply_date: supply,
        ..DraftInput::default()
    }
}

#[test]
fn drafts_refuse_an_implausible_year() {
    let (mut db, customer) = ready_db();
    for actor in ACTORS {
        for bad in [
            date(-5, 1, 1),
            date(26, 1, 15),
            date(1999, 12, 31),
            date(2101, 1, 1),
            date(9999, 12, 31),
        ] {
            let input = dated(Some(bad), Some(bad));
            let err = service::invoices::create_draft(&mut db, actor, input, today())
                .expect_err("create");
            let expected = "validation failed: issue_date (out_of_range), \
                            taxable_supply_date (out_of_range)";
            assert_eq!(err.to_string(), expected, "{bad}");

            let draft = demo_draft(&mut db, actor, &customer);
            let patch = DraftPatch {
                taxable_supply_date: Some(bad),
                ..DraftPatch::default()
            };
            let err = service::invoices::update_draft(&mut db, actor, draft.id, patch, today())
                .expect_err("update");
            assert_eq!(
                err.to_string(),
                "validation failed: taxable_supply_date (out_of_range)"
            );
        }
        for good in [date(2000, 1, 1), date(2100, 12, 31)] {
            service::invoices::create_draft(&mut db, actor, dated(Some(good), Some(good)), today())
                .expect("both ends of the range are allowed");
        }
    }
}

/// A draft saved before the bound existed is stopped at request and at issue.
#[test]
fn an_older_draft_is_refused_when_issued() {
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Mcp, &customer);
    db.conn()
        .execute(
            "UPDATE invoices SET issue_date = '0026-01-15' WHERE id = ?1",
            params![draft.id.to_string()],
        )
        .expect("old data");
    // The supply date defaults to the issue date, so both are named.
    let expected =
        "validation failed: issue_date (out_of_range), taxable_supply_date (out_of_range)";
    let err = service::approvals::request_issue(&mut db, Actor::Mcp, draft.id, today())
        .expect_err("request");
    assert_eq!(err.to_string(), expected);
    let err =
        service::issuing::issue_invoice(&mut db, Actor::Gui, draft.id, today()).expect_err("issue");
    assert_eq!(err.to_string(), expected);

    let patch = DraftPatch {
        issue_date: Some(today()),
        ..DraftPatch::default()
    };
    service::invoices::update_draft(&mut db, Actor::Gui, draft.id, patch, today()).expect("fix");
    service::issuing::issue_invoice(&mut db, Actor::Gui, draft.id, today()).expect("issue");
}
