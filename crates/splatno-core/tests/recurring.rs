//! Recurring templates (F16): drafts on schedule, never issued invoices.

mod common;

use common::{date, line, ready_db, today};
use rust_decimal_macros::dec;
use splatno_core::db;
use splatno_core::domain::actor::Actor;
use splatno_core::domain::contact::Contact;
use splatno_core::domain::invoice::InvoiceStatus;
use splatno_core::domain::recurring::{MAX_CATCH_UP, Schedule, TemplateData};
use splatno_core::service::{self, recurring};
use splatno_core::{Database, Error};

fn monthly_on(day: u32) -> Schedule {
    Schedule {
        day_of_month: day,
        interval_months: 1,
    }
}

fn template_data(customer: &Contact, starts_on: chrono::NaiveDate) -> TemplateData {
    TemplateData {
        name: "Měsíční vývoj".into(),
        contact_id: customer.id,
        schedule: monthly_on(1),
        starts_on: Some(starts_on),
        active: true,
        note: "Fakturujeme za {PREV_MM}/{PREV_YYYY}".into(),
        lines: vec![line(
            "Vývoj software {PREV_MM}/{PREV_YYYY}",
            dec!(160),
            "800",
        )],
        ..TemplateData::default()
    }
}

fn drafts(db: &Database) -> Vec<splatno_core::domain::invoice::Invoice> {
    let filter = db::invoices::InvoiceFilter {
        status: Some(InvoiceStatus::Draft),
        limit: 100,
        ..Default::default()
    };
    db::invoices::list(db.conn(), &filter).expect("list")
}

#[test]
fn creates_draft_on_due_date_with_filled_placeholders() {
    let (mut db, customer) = ready_db();
    let template = recurring::create_template(
        &mut db,
        Actor::Gui,
        template_data(&customer, today()),
        today(),
    )
    .expect("template");
    // Today is 2026-11-02, so the first 1st on or after it is 1 December.
    assert_eq!(template.next_run_on, Some(date(2026, 12, 1)));

    let report = recurring::run_due(&mut db, Actor::Cli, date(2026, 11, 30)).expect("run");
    assert!(report.created.is_empty() && report.failed.is_empty());

    let report = recurring::run_due(&mut db, Actor::Cli, date(2026, 12, 1)).expect("run");
    assert_eq!(report.created.len(), 1);
    assert!(report.failed.is_empty());
    let created = &report.created[0];
    assert_eq!(created.occurrence_on, date(2026, 12, 1));

    let draft = db::invoices::get(db.conn(), created.invoice_id)
        .expect("get")
        .expect("exists");
    assert_eq!(draft.status, InvoiceStatus::Draft, "never issued");
    assert_eq!(draft.number, None);
    assert_eq!(draft.issue_date, None, "dated when issued");
    assert_eq!(draft.contact_id, Some(customer.id));
    assert_eq!(draft.created_by, Actor::Cli);
    assert_eq!(draft.note, "Fakturujeme za 11/2026");
    assert_eq!(draft.lines[0].description, "Vývoj software 11/2026");
    assert_eq!(draft.totals.total.to_string(), "128000.00");

    let template = db::recurring::get(db.conn(), template.id)
        .expect("get")
        .expect("exists");
    assert_eq!(template.last_run_on, Some(date(2026, 12, 1)));
    assert_eq!(template.next_run_on, Some(date(2027, 1, 1)));
}

#[test]
fn running_twice_creates_nothing_new() {
    let (mut db, customer) = ready_db();
    recurring::create_template(
        &mut db,
        Actor::Gui,
        template_data(&customer, today()),
        today(),
    )
    .expect("template");
    let first = recurring::run_due(&mut db, Actor::Cli, date(2026, 12, 1)).expect("run");
    let second = recurring::run_due(&mut db, Actor::Gui, date(2026, 12, 1)).expect("run");
    assert_eq!(first.created.len(), 1);
    assert!(second.created.is_empty());
    assert_eq!(drafts(&db).len(), 1);
}

#[test]
fn catches_up_missed_months_with_a_cap() {
    let (mut db, customer) = ready_db();
    recurring::create_template(
        &mut db,
        Actor::Gui,
        template_data(&customer, date(2026, 9, 1)),
        today(),
    )
    .expect("template");
    // Computer was off: September, October and November are due.
    let report = recurring::run_due(&mut db, Actor::Gui, today()).expect("run");
    let months: Vec<_> = report.created.iter().map(|c| c.occurrence_on).collect();
    assert_eq!(
        months,
        [date(2026, 9, 1), date(2026, 10, 1), date(2026, 11, 1)]
    );
    let mut notes: Vec<_> = drafts(&db).into_iter().map(|d| d.note).collect();
    notes.sort();
    assert_eq!(
        notes,
        [
            "Fakturujeme za 08/2026",
            "Fakturujeme za 09/2026",
            "Fakturujeme za 10/2026"
        ]
    );

    // Two years off: one run creates at most MAX_CATCH_UP drafts.
    let report = recurring::run_due(&mut db, Actor::Gui, date(2028, 12, 1)).expect("run");
    assert_eq!(report.created.len(), MAX_CATCH_UP);
}

#[test]
fn deleted_draft_is_not_recreated() {
    let (mut db, customer) = ready_db();
    let template = recurring::create_template(
        &mut db,
        Actor::Gui,
        template_data(&customer, today()),
        today(),
    )
    .expect("template");
    let report = recurring::run_due(&mut db, Actor::Cli, date(2026, 12, 1)).expect("run");
    service::invoices::delete_draft(&mut db, Actor::Gui, report.created[0].invoice_id)
        .expect("delete");

    // Even with the schedule moved back by hand, December is not repeated.
    db.conn()
        .execute(
            "UPDATE recurring_templates SET next_run_on = '2026-12-01' WHERE id = ?1",
            [template.id],
        )
        .expect("hand edit");
    let report = recurring::run_due(&mut db, Actor::Cli, date(2026, 12, 15)).expect("run");
    assert!(report.created.is_empty());
    assert!(drafts(&db).is_empty());
    let runs = db::recurring::runs(db.conn(), template.id).expect("runs");
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].invoice_id, None, "run kept, link cleared");
    let template = db::recurring::get(db.conn(), template.id)
        .expect("get")
        .expect("exists");
    assert_eq!(template.next_run_on, Some(date(2027, 1, 1)));
}

#[test]
fn paused_template_skips_and_resumes_from_today() {
    let (mut db, customer) = ready_db();
    let template = recurring::create_template(
        &mut db,
        Actor::Gui,
        template_data(&customer, today()),
        today(),
    )
    .expect("template");
    recurring::set_active(&mut db, Actor::Gui, template.id, false, today()).expect("pause");
    let report = recurring::run_due(&mut db, Actor::Cli, date(2027, 2, 10)).expect("run");
    assert!(report.created.is_empty());

    let resumed = recurring::set_active(&mut db, Actor::Gui, template.id, true, date(2027, 2, 10))
        .expect("resume");
    assert_eq!(resumed.next_run_on, Some(date(2027, 3, 1)));
}

#[test]
fn ends_on_stops_the_schedule() {
    let (mut db, customer) = ready_db();
    let data = TemplateData {
        ends_on: Some(date(2027, 1, 15)),
        ..template_data(&customer, today())
    };
    let template = recurring::create_template(&mut db, Actor::Gui, data, today()).expect("t");
    let report = recurring::run_due(&mut db, Actor::Cli, date(2027, 6, 1)).expect("run");
    assert_eq!(report.created.len(), 2, "December and January");
    let template = db::recurring::get(db.conn(), template.id)
        .expect("get")
        .expect("exists");
    assert_eq!(template.next_run_on, None);
}

#[test]
fn changing_the_day_does_not_double_a_month() {
    let (mut db, customer) = ready_db();
    let template = recurring::create_template(
        &mut db,
        Actor::Gui,
        template_data(&customer, today()),
        today(),
    )
    .expect("template");
    recurring::run_due(&mut db, Actor::Cli, date(2026, 12, 1)).expect("run");
    let data = TemplateData {
        schedule: monthly_on(15),
        ..template.data
    };
    let updated =
        recurring::update_template(&mut db, Actor::Gui, template.id, data, date(2026, 12, 2))
            .expect("update");
    assert_eq!(updated.next_run_on, Some(date(2027, 1, 15)));
}

#[test]
fn template_from_issued_invoice() {
    let (mut db, customer) = ready_db();
    let draft = common::demo_draft(&mut db, Actor::Gui, &customer);
    let issued =
        service::issuing::issue_invoice(&mut db, Actor::Gui, draft.id, today()).expect("issue");
    let template = recurring::create_template_from_invoice(
        &mut db,
        Actor::Gui,
        issued.id,
        "Podle faktury".into(),
        monthly_on(31),
        today(),
    )
    .expect("template");
    assert_eq!(template.data.contact_id, customer.id);
    assert_eq!(template.data.lines.len(), issued.lines.len());
    assert_eq!(
        template.data.lines[1].unit_price,
        issued.lines[1].unit_price
    );
    assert_eq!(template.next_run_on, Some(date(2026, 11, 30)));
}

#[test]
fn invalid_templates_are_refused() {
    let (mut db, customer) = ready_db();
    let no_lines = TemplateData {
        lines: Vec::new(),
        ..template_data(&customer, today())
    };
    let error =
        recurring::create_template(&mut db, Actor::Gui, no_lines, today()).expect_err("no lines");
    assert_eq!(error.code(), "validation_failed");

    let unknown_contact = TemplateData {
        contact_id: 999,
        ..template_data(&customer, today())
    };
    let error = recurring::create_template(&mut db, Actor::Gui, unknown_contact, today())
        .expect_err("no contact");
    assert!(matches!(error, Error::NotFound { .. }));

    // A non-payer template cannot carry a VAT rate.
    let mut with_vat = template_data(&customer, today());
    with_vat.lines[0].vat_rate = Some("21".parse().expect("rate"));
    let error =
        recurring::create_template(&mut db, Actor::Gui, with_vat, today()).expect_err("vat");
    assert_eq!(error.issues()[0].field, "lines.vat_rate");
}

#[test]
fn mcp_cannot_manage_or_run_templates() {
    let (mut db, customer) = ready_db();
    let error = recurring::create_template(
        &mut db,
        Actor::Mcp,
        template_data(&customer, today()),
        today(),
    )
    .expect_err("mcp");
    assert_eq!(error.code(), "gui_only");
    let error = recurring::run_due(&mut db, Actor::Mcp, today()).expect_err("mcp");
    assert_eq!(error.code(), "gui_only");
}

#[test]
fn failing_template_is_reported_and_retried() {
    let (mut db, customer) = ready_db();
    let template = recurring::create_template(
        &mut db,
        Actor::Gui,
        template_data(&customer, today()),
        today(),
    )
    .expect("template");
    // Break the template behind core's back: a line price out of range.
    db.conn()
        .execute(
            "UPDATE recurring_template_lines SET unit_price_minor = 9223372036854775807",
            [],
        )
        .expect("hand edit");
    let report = recurring::run_due(&mut db, Actor::Cli, date(2026, 12, 1)).expect("run");
    assert!(report.created.is_empty());
    assert_eq!(report.failed.len(), 1);
    assert_eq!(report.failed[0].template_id, template.id);
    assert_eq!(report.failed[0].occurrence_on, Some(date(2026, 12, 1)));
    assert_eq!(report.failed[0].code, "validation_failed");
    assert!(drafts(&db).is_empty());
    let template = db::recurring::get(db.conn(), template.id)
        .expect("get")
        .expect("exists");
    assert_eq!(
        template.next_run_on,
        Some(date(2026, 12, 1)),
        "not advanced"
    );
}

/// Text no invoice font has is refused when the template is saved, not by
/// every later run.
#[test]
fn a_template_with_unprintable_text_is_refused() {
    let (mut db, customer) = ready_db();
    let data = TemplateData {
        note: "Díky 🎉".into(),
        ..template_data(&customer, today())
    };
    let error =
        recurring::create_template(&mut db, Actor::Gui, data.clone(), today()).expect_err("emoji");
    assert_eq!(
        error.issues()[0].to_string(),
        "note (unsupported_character)"
    );
    let good = template_data(&customer, today());
    let id = recurring::create_template(&mut db, Actor::Gui, good, today())
        .expect("template")
        .id;
    recurring::update_template(&mut db, Actor::Gui, id, data, today()).expect_err("emoji");
}

/// One template from before that check and one that cannot even be read are
/// reported by name or number; the good one after them gets its draft.
#[test]
fn bad_templates_do_not_stop_the_good_one() {
    let (mut db, customer) = ready_db();
    let ids: Vec<i64> = (0..3)
        .map(|_| {
            let data = template_data(&customer, today());
            recurring::create_template(&mut db, Actor::Gui, data, today())
                .expect("template")
                .id
        })
        .collect();
    db.conn()
        .execute(
            "UPDATE recurring_templates SET note = 'Díky 🎉' WHERE id = ?1",
            [ids[0]],
        )
        .expect("old note");
    db.conn()
        .execute(
            "UPDATE recurring_template_lines SET quantity = 'x' WHERE template_id = ?1",
            [ids[1]],
        )
        .expect("damage");
    let report = recurring::run_due(&mut db, Actor::Cli, date(2026, 12, 1)).expect("run");
    let created: Vec<i64> = report.created.iter().map(|c| c.template_id).collect();
    assert_eq!(created, [ids[2]]);
    let failed: Vec<_> = report
        .failed
        .iter()
        .map(|f| (f.template_id, f.code))
        .collect();
    assert_eq!(
        failed,
        [(ids[0], "validation_failed"), (ids[1], "database_error")]
    );
    assert_eq!(
        report.failed[0].issues[0].to_string(),
        "note (unsupported_character)"
    );
    assert_eq!(drafts(&db).len(), 1);
}

#[test]
fn find_invoice_by_number_or_id() {
    let (mut db, customer) = ready_db();
    let draft = common::demo_draft(&mut db, Actor::Gui, &customer);
    let issued =
        service::issuing::issue_invoice(&mut db, Actor::Gui, draft.id, today()).expect("issue");
    let number = issued.number.clone().expect("number");
    assert_eq!(
        service::invoices::find(&db, &number).expect("by number").id,
        issued.id
    );
    assert_eq!(
        service::invoices::find(&db, &issued.id.to_string())
            .expect("by id")
            .id,
        issued.id
    );
    assert!(matches!(
        service::invoices::find(&db, "nope"),
        Err(Error::NotFound { .. })
    ));
    assert_eq!(recurring::list_templates(&db).expect("list").len(), 0);
}

/// Editing used to compute the schedule from the start again, and the next
/// run created drafts for the months the pause had skipped.
#[test]
fn editing_a_resumed_template_does_not_recreate_skipped_months() {
    let (mut db, customer) = ready_db();
    let data = template_data(&customer, today());
    let id = recurring::create_template(&mut db, Actor::Gui, data, today())
        .expect("template")
        .id;
    let resumed_on = date(2027, 2, 10);
    recurring::set_active(&mut db, Actor::Gui, id, false, today()).expect("pause");
    let resumed = recurring::set_active(&mut db, Actor::Gui, id, true, resumed_on).expect("resume");

    let renamed = TemplateData {
        name: "Nový název".into(),
        ..resumed.data
    };
    let edited =
        recurring::update_template(&mut db, Actor::Gui, id, renamed, resumed_on).expect("edit");
    assert_eq!(edited.next_run_on, Some(date(2027, 3, 1)));
    let report = recurring::run_due(&mut db, Actor::Cli, resumed_on).expect("run");
    assert_eq!(report.created, []);

    // An earlier start date is an explicit wish for earlier drafts.
    let earlier = TemplateData {
        starts_on: Some(date(2027, 1, 1)),
        ..edited.data
    };
    let edited =
        recurring::update_template(&mut db, Actor::Gui, id, earlier, resumed_on).expect("edit");
    assert_eq!(edited.next_run_on, Some(date(2027, 1, 1)));
}

#[test]
fn an_edit_that_resumes_a_template_skips_the_paused_months() {
    let (mut db, customer) = ready_db();
    let data = template_data(&customer, today());
    let id = recurring::create_template(&mut db, Actor::Gui, data, today())
        .expect("template")
        .id;
    let paused = recurring::set_active(&mut db, Actor::Gui, id, false, today()).expect("pause");
    let active = TemplateData {
        active: true,
        ..paused.data
    };
    let edited = recurring::update_template(&mut db, Actor::Gui, id, active, date(2027, 2, 10))
        .expect("edit");
    assert_eq!(edited.next_run_on, Some(date(2027, 3, 1)));
}
