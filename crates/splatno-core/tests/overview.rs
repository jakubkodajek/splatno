//! Dashboard figures over a small demo ledger.

mod common;

use common::{date, demo_draft, ready_db, today};
use splatno_core::domain::actor::Actor;
use splatno_core::domain::invoice::DraftPatch;
use splatno_core::money::Amount;
use splatno_core::service;

#[test]
fn dashboard_sums_issued_paid_and_overdue() {
    let (mut db, customer) = ready_db();

    // Issued in October, due 14 days later, still unpaid on 2 November.
    let october = demo_draft(&mut db, Actor::Gui, &customer);
    let october =
        service::issuing::issue_invoice(&mut db, Actor::Gui, october.id, date(2026, 10, 1))
            .expect("issue october");

    // Issued and paid in November.
    let november = demo_draft(&mut db, Actor::Gui, &customer);
    let november =
        service::issuing::issue_invoice(&mut db, Actor::Gui, november.id, today()).expect("issue");
    service::invoices::mark_paid(&mut db, Actor::Gui, november.id, today(), today()).expect("paid");

    // A draft and an open approval request.
    let draft = demo_draft(&mut db, Actor::Mcp, &customer);
    service::approvals::request_issue(&mut db, Actor::Mcp, draft.id, today()).expect("request");

    let total = october.totals.total;
    assert_eq!(total, november.totals.total);

    let d = service::overview::dashboard(&mut db, today()).expect("dashboard");
    assert_eq!(d.month.invoiced, total);
    assert_eq!(d.month.paid, total);
    assert_eq!(d.year.invoiced, total + total);
    assert_eq!(d.year.paid, total);
    assert_eq!(d.outstanding.unpaid, total);
    assert_eq!(d.outstanding.overdue, total);
    assert_eq!(d.outstanding.overdue_count, 1);
    assert_eq!(d.overdue.len(), 1);
    assert_eq!(d.overdue[0].id, october.id);
    assert_eq!(d.overdue[0].customer_name, customer.data.name);
    assert_eq!(d.clients.len(), 1);
    assert_eq!(d.clients[0].invoice_count, 2);
    // Non-payer: the VAT base equals the total.
    assert_eq!(d.vat.turnover, total + total);
    assert_eq!(d.flat_tax.income, total);
    assert_eq!(d.flat_tax.lowest_band, Some(1));
    assert_eq!(d.draft_count, 1);
    assert_eq!(d.pending_approvals, 1);
}

/// An invoice dated the last day of the month counts at once, in the month as
/// in the year; the first day of the next month does not.
#[test]
fn month_figure_runs_to_the_last_day_of_the_month() {
    let (mut db, customer) = ready_db();
    let mut total = Amount::ZERO;
    for issue_date in [date(2026, 11, 30), date(2026, 12, 1)] {
        let draft = demo_draft(&mut db, Actor::Gui, &customer);
        let patch = DraftPatch {
            issue_date: Some(issue_date),
            ..DraftPatch::default()
        };
        service::invoices::update_draft(&mut db, Actor::Gui, draft.id, patch, today())
            .expect("date");
        service::issuing::issue_invoice(&mut db, Actor::Gui, draft.id, today()).expect("issue");
        total = draft.totals.total;
    }
    let d = service::overview::dashboard(&mut db, today()).expect("dashboard");
    assert_eq!(
        (d.month.from, d.month.to),
        (date(2026, 11, 1), date(2026, 11, 30))
    );
    assert_eq!(d.month.invoiced, total);
    assert_eq!(d.year.invoiced, total + total);
}

#[test]
fn dashboard_of_empty_database_is_zero() {
    let mut db = splatno_core::Database::open_in_memory().expect("open");
    let d = service::overview::dashboard(&mut db, today()).expect("dashboard");
    assert_eq!(d.year.invoiced, Amount::ZERO);
    assert_eq!(d.outstanding.unpaid_count, 0);
    assert!(d.overdue.is_empty() && d.clients.is_empty());
    assert_eq!(d.flat_tax.lowest_band, Some(1));
}

#[test]
fn flat_tax_limits_follow_the_profile_expense_rate() {
    use splatno_core::domain::profile::ExpenseRate;
    use splatno_core::service::overview::flat_tax_band_limits;

    let (mut db, _) = ready_db();
    // Default profile: 60 % (trades such as IT), saved and read back.
    let d = service::overview::dashboard(&mut db, today()).expect("dashboard");
    assert_eq!(d.flat_tax.expense_rate, ExpenseRate::Rate60);
    assert_eq!(
        d.flat_tax.band_limits,
        flat_tax_band_limits(ExpenseRate::Rate60)
    );

    let mut profile = common::demo_profile();
    profile.expense_rate = ExpenseRate::Rate40;
    service::profile::save_profile(&mut db, Actor::Gui, profile).expect("save");
    let d = service::overview::dashboard(&mut db, today()).expect("dashboard");
    assert_eq!(d.flat_tax.expense_rate, ExpenseRate::Rate40);
    assert_eq!(
        d.flat_tax.band_limits,
        flat_tax_band_limits(ExpenseRate::Rate40)
    );
}

#[test]
fn payment_alerts_and_reminder_text() {
    let (mut db, customer) = ready_db();
    // Issued 1 October, due 14 days later: overdue on 2 November.
    let october = demo_draft(&mut db, Actor::Gui, &customer);
    let october =
        service::issuing::issue_invoice(&mut db, Actor::Gui, october.id, date(2026, 10, 1))
            .expect("issue october");
    // Issued today (2 November), due 16 November.
    let november = demo_draft(&mut db, Actor::Gui, &customer);
    let november =
        service::issuing::issue_invoice(&mut db, Actor::Gui, november.id, today()).expect("issue");

    let alerts = service::overview::payment_alerts(&mut db, today()).expect("alerts");
    assert_eq!(alerts.overdue.len(), 1);
    assert_eq!(alerts.overdue[0].id, october.id);
    assert!(alerts.due_soon.is_empty());

    // The day before the due date the November invoice is due soon.
    let alerts = service::overview::payment_alerts(&mut db, date(2026, 11, 15)).expect("alerts");
    assert_eq!(alerts.due_soon.len(), 1);
    assert_eq!(alerts.due_soon[0].id, november.id);

    let number = october.number.clone().expect("number");
    let text = service::documents::reminder_text(&mut db, october.id, today()).expect("reminder");
    assert!(text.subject.contains(&number), "{}", text.subject);
    assert!(text.body.contains("1000000005/2010"), "{}", text.body);
    assert!(text.body.contains("15. 10. 2026"), "{}", text.body);

    // Not overdue yet, and paid: no reminder.
    let err =
        service::documents::reminder_text(&mut db, november.id, today()).expect_err("no reminder");
    assert_eq!(err.code(), "invoice_not_overdue");
    service::invoices::mark_paid(&mut db, Actor::Gui, october.id, today(), today()).expect("paid");
    let err =
        service::documents::reminder_text(&mut db, october.id, today()).expect_err("no reminder");
    assert_eq!(err.code(), "invoice_not_overdue");
    let alerts = service::overview::payment_alerts(&mut db, today()).expect("alerts");
    assert!(alerts.is_empty());
}
