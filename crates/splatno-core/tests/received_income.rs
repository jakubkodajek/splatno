//! Income is the money that arrived, on the day it arrived: part payments,
//! instalments, payments marked by hand and payments the bank took back.

mod common;

use chrono::NaiveDate;
use common::bank::*;
use common::*;
use serde_json::{Value, json};
use splatno_core::db::invoices::InvoiceFilter;
use splatno_core::domain::actor::Actor;
use splatno_core::domain::contact::ContactData;
use splatno_core::domain::invoice::{Invoice, InvoiceStatus};
use splatno_core::domain::payment_match::MatchKind;
use splatno_core::domain::profile::NewBankAccount;
use splatno_core::error::{Issue, IssueCode};
use splatno_core::export;
use splatno_core::money::{Amount, Currency};
use splatno_core::service;
use splatno_core::service::bank::{InvoiceCandidate, SeenMatch};
use splatno_core::service::overview::Dashboard;
use uuid::Uuid;

/// The usual invoice date; the invoice is due on 15 November.
fn issued_on() -> NaiveDate {
    date(2026, 11, 1)
}

fn czk(text: &str) -> Amount {
    text.parse().expect("amount")
}

fn vs(invoice: &Invoice) -> String {
    invoice.variable_symbol.clone().expect("variable symbol")
}

fn dashboard(bench: &mut Bench, today: NaiveDate) -> Dashboard {
    service::overview::dashboard(&mut bench.db, today).expect("dashboard")
}

/// Money received in the month of `day`, as the dashboard shows it.
fn month_income(bench: &mut Bench, day: NaiveDate) -> Amount {
    dashboard(bench, day).month.paid
}

/// Money received in a year. Every figure that is built on it must agree.
fn year_income(bench: &mut Bench, year: i32) -> Amount {
    let d = dashboard(bench, date(year, 12, 31));
    assert_eq!(d.flat_tax.income, d.year.paid, "flat-tax tracker");
    let report = service::obligations::obligations(&mut bench.db, date(year, 12, 31), year)
        .expect("obligations");
    assert_eq!(report.income, d.year.paid, "obligations report");
    d.year.paid
}

fn unpaid(bench: &mut Bench) -> Amount {
    let today = bench.today();
    dashboard(bench, today).outstanding.unpaid
}

/// (received, outstanding, a payment was reversed), as the front ends get
/// them. The invoice list and the detail must agree.
fn settled(bench: &mut Bench, id: Uuid) -> Value {
    let today = bench.today();
    let detail = service::queries::invoice_detail(&mut bench.db, id, today).expect("detail");
    let detail = serde_json::to_value(detail).expect("json");
    let filter = InvoiceFilter {
        limit: 100,
        ..InvoiceFilter::default()
    };
    let rows = service::queries::invoice_summaries(&mut bench.db, &filter, today).expect("list");
    let row = rows.iter().find(|row| row.id == id).expect("listed");
    let row = serde_json::to_value(row).expect("json");
    let pick = |v: &Value| json!([v["received"], v["outstanding"], v["payment_reversed"]]);
    assert_eq!(pick(&detail), pick(&row), "list and detail");
    pick(&row)
}

fn mark_paid(bench: &mut Bench, id: Uuid, day: NaiveDate) {
    service::invoices::mark_paid(&mut bench.db, Actor::Gui, id, day, day).expect("by hand");
}

/// An invoice over 8 500 CZK of which 5 000 came on 20 November.
fn partly_paid(bench: &mut Bench) -> Invoice {
    let invoice = bench.issue("8500.00", issued_on());
    bench.sync(&[first_part(&invoice)]);
    bench
        .confirm(1, invoice.id, MatchKind::VsOnly)
        .expect("confirm the part");
    bench.invoice(invoice.id)
}

fn first_part(invoice: &Invoice) -> Row {
    row(1, "2026-11-20", "5000.00").vs(&vs(invoice)).order(500)
}

// --- Part payments ------------------------------------------------------------

#[test]
fn a_part_payment_counts_only_what_arrived() {
    let mut bench = Bench::connected();
    let invoice = partly_paid(&mut bench);
    assert_eq!(invoice.status, InvoiceStatus::PartiallyPaid);
    assert_eq!(invoice.paid_at, None, "not paid yet");
    assert_eq!(month_income(&mut bench, date(2026, 11, 30)), czk("5000"));
    assert_eq!(month_income(&mut bench, date(2026, 12, 15)), Amount::ZERO);
    assert_eq!(year_income(&mut bench, 2026), czk("5000"));
    assert_eq!(unpaid(&mut bench), czk("3500"));
    assert_eq!(
        settled(&mut bench, invoice.id),
        json!([500_000, 350_000, false])
    );
}

/// Overdue sums, the overdue list and the alerts name what is still owed.
#[test]
fn a_part_payment_leaves_only_the_rest_overdue() {
    let mut bench = Bench::connected();
    partly_paid(&mut bench);
    let today = bench.today();
    let d = dashboard(&mut bench, today);
    assert_eq!(d.outstanding.overdue, czk("3500"));
    assert_eq!(
        (d.outstanding.unpaid_count, d.outstanding.overdue_count),
        (1, 1)
    );
    let listed = serde_json::to_value(&d.overdue).expect("json");
    assert_eq!(listed[0]["total"], 850_000);
    assert_eq!(listed[0]["outstanding"], 350_000);
    let alerts = service::overview::payment_alerts(&mut bench.db, today).expect("alerts");
    let alerts = serde_json::to_value(alerts).expect("json");
    assert_eq!(alerts["overdue"][0]["outstanding"], 350_000);
}

#[test]
fn a_second_instalment_completes_the_invoice_and_each_month_keeps_its_own() {
    let mut bench = Bench::connected();
    let invoice = partly_paid(&mut bench);
    bench.sync(&[row(2, "2026-12-12", "3500.00").vs(&vs(&invoice))]);
    // The rest fits exactly, so one click confirms it.
    bench
        .confirm(2, invoice.id, MatchKind::Exact)
        .expect("confirm the rest");
    let paid = bench.invoice(invoice.id);
    assert_eq!(paid.status, InvoiceStatus::Paid);
    assert_eq!(paid.paid_at, Some(date(2026, 12, 12)));
    assert_eq!(month_income(&mut bench, date(2026, 11, 30)), czk("5000"));
    assert_eq!(month_income(&mut bench, date(2026, 12, 15)), czk("3500"));
    assert_eq!(year_income(&mut bench, 2026), czk("8500"));
    assert_eq!(unpaid(&mut bench), Amount::ZERO);
    assert_eq!(settled(&mut bench, invoice.id), json!([850_000, 0, false]));
}

/// The candidate of a movement as a screen shows it.
fn shown(bench: &mut Bench, bank_ref: u64) -> InvoiceCandidate {
    let movement = bench.movement(bank_ref);
    let overview = bench.overview();
    let suggestion = overview
        .suggestions
        .iter()
        .find(|s| s.movement.id == movement)
        .expect("suggested");
    suggestion.candidates[0].clone()
}

/// The box said "part paid, 50 remains". Meanwhile another payment came in,
/// so the same click would now mark the invoice paid for good.
#[test]
fn a_part_payment_that_would_now_complete_the_invoice_is_refused() {
    let mut bench = Bench::connected();
    let invoice = bench.issue("100.00", issued_on());
    bench.sync(&[
        row(1, "2026-11-20", "50.00").vs(&vs(&invoice)),
        row(2, "2026-11-21", "60.00").vs(&vs(&invoice)),
    ]);
    let seen = shown(&mut bench, 1);
    let other = shown(&mut bench, 2);
    bench.confirm_seen(2, &other).expect("nothing changed yet");
    let err = bench.confirm_seen(1, &seen).expect_err("stale");
    assert_eq!(err.code(), "bank_match_changed");
    assert_eq!(bench.count("bank_payment_links"), 1);
    assert_eq!(
        bench.invoice(invoice.id).status,
        InvoiceStatus::PartiallyPaid
    );

    let seen = shown(&mut bench, 1);
    bench.confirm_seen(1, &seen).expect("seen again");
    assert_eq!(bench.invoice(invoice.id).status, InvoiceStatus::Paid);
}

/// The user marked the invoice paid while the list was open: the payment
/// would only be linked, not mark it paid as the screen said.
#[test]
fn an_invoice_marked_paid_meanwhile_is_refused() {
    let mut bench = Bench::connected();
    let invoice = bench.issue("100.00", issued_on());
    bench.sync(&[row(1, "2026-11-20", "50.00")]);
    let movement = bench.movement(1);
    let seen = service::bank::assignable_invoices(&mut bench.db, Actor::Gui, movement)
        .expect("assignable")
        .remove(0);
    mark_paid(&mut bench, invoice.id, date(2026, 12, 1));
    let err = bench.confirm_seen(1, &seen).expect_err("stale");
    assert_eq!(err.code(), "bank_match_changed");
    assert_eq!(bench.count("bank_payment_links"), 0);
}

#[test]
fn a_second_part_payment_can_leave_a_rest() {
    let mut bench = Bench::connected();
    let invoice = bench.issue("100.00", issued_on());
    let payment = |id, day, amount| row(id, day, amount).vs(&vs(&invoice));
    bench.sync(&[
        payment(1, "2026-11-20", "30.00"),
        payment(2, "2026-11-25", "31.00"),
        payment(3, "2026-12-05", "39.00"),
    ]);
    for (bank_ref, kind, status, settled_now) in [
        (
            1,
            MatchKind::VsOnly,
            InvoiceStatus::PartiallyPaid,
            json!([3_000, 7_000, false]),
        ),
        (
            2,
            MatchKind::VsOnly,
            InvoiceStatus::PartiallyPaid,
            json!([6_100, 3_900, false]),
        ),
        (
            3,
            MatchKind::Exact,
            InvoiceStatus::Paid,
            json!([10_000, 0, false]),
        ),
    ] {
        bench.confirm(bank_ref, invoice.id, kind).expect("confirm");
        assert_eq!(bench.invoice(invoice.id).status, status, "{bank_ref}");
        assert_eq!(settled(&mut bench, invoice.id), settled_now, "{bank_ref}");
    }
    assert_eq!(bench.invoice(invoice.id).paid_at, Some(date(2026, 12, 5)));
}

/// A payment the bank took back does not set the day the invoice was paid.
#[test]
fn a_reversed_later_part_does_not_set_the_payment_day() {
    let mut bench = Bench::connected();
    let invoice = bench.issue("100.00", issued_on());
    let late = row(1, "2026-12-10", "40.00").vs(&vs(&invoice)).order(500);
    bench.sync(std::slice::from_ref(&late));
    bench
        .confirm(1, invoice.id, MatchKind::VsOnly)
        .expect("part");
    bench.sync(&[
        late,
        row(2, "2026-12-11", "-40.00").order(500),
        row(3, "2026-12-05", "100.00").vs(&vs(&invoice)),
    ]);
    bench
        .confirm(3, invoice.id, MatchKind::Exact)
        .expect("whole");
    assert_eq!(bench.invoice(invoice.id).paid_at, Some(date(2026, 12, 5)));
}

#[test]
fn instalments_across_new_year_land_in_their_own_years() {
    let mut bench = Bench::connected();
    let invoice = bench.issue("8500.00", date(2026, 12, 1));
    bench.sync(&[row(1, "2026-12-10", "5000.00").vs(&vs(&invoice))]);
    bench
        .confirm(1, invoice.id, MatchKind::VsOnly)
        .expect("confirm the part");
    bench.clock.set(utc(2027, 1, 20, 12, 0, 0));
    bench.sync(&[row(2, "2027-01-08", "3500.00").vs(&vs(&invoice))]);
    bench
        .confirm(2, invoice.id, MatchKind::Exact)
        .expect("confirm the rest");
    assert_eq!(year_income(&mut bench, 2026), czk("5000"));
    assert_eq!(year_income(&mut bench, 2027), czk("3500"));
}

#[test]
fn the_rest_marked_paid_by_hand_counts_on_the_day_entered() {
    let mut bench = Bench::connected();
    let invoice = partly_paid(&mut bench);
    mark_paid(&mut bench, invoice.id, date(2026, 12, 3));
    let paid = bench.invoice(invoice.id);
    assert_eq!(paid.status, InvoiceStatus::Paid);
    assert_eq!(paid.paid_at, Some(date(2026, 12, 3)));
    assert_eq!(month_income(&mut bench, date(2026, 11, 30)), czk("5000"));
    assert_eq!(month_income(&mut bench, date(2026, 12, 15)), czk("3500"));
    assert_eq!(settled(&mut bench, invoice.id), json!([850_000, 0, false]));
}

#[test]
fn an_overpayment_counts_in_full_and_leaves_nothing_open() {
    let mut bench = Bench::connected();
    let invoice = bench.issue("8500.00", issued_on());
    bench.sync(&[row(1, "2026-12-10", "9000.00").vs(&vs(&invoice))]);
    bench
        .confirm(1, invoice.id, MatchKind::VsOnly)
        .expect("confirm");
    assert_eq!(bench.invoice(invoice.id).status, InvoiceStatus::Paid);
    assert_eq!(year_income(&mut bench, 2026), czk("9000"));
    assert_eq!(unpaid(&mut bench), Amount::ZERO);
    assert_eq!(settled(&mut bench, invoice.id), json!([900_000, 0, false]));
}

#[test]
fn a_part_payment_is_audited_and_not_as_paid() {
    let mut bench = Bench::connected();
    let invoice = partly_paid(&mut bench);
    let movement = bench.movement(1);
    let history = bench.audit("invoice", invoice.id);
    assert!(history.iter().all(|entry| entry.action != "mark_paid"));
    let entry = history.last().expect("entry");
    assert_eq!(
        (entry.action.as_str(), entry.actor),
        ("part_payment", Actor::Gui)
    );
    assert_eq!(
        entry.diff,
        json!({ "received_on": "2026-11-20", "source": "bank", "movement_id": movement })
    );
}

/// The same rule as for a payment of the whole invoice.
#[test]
fn a_part_payment_booked_in_the_future_is_refused() {
    let mut bench = Bench::connected();
    let invoice = bench.issue("8500.00", issued_on());
    bench.sync(&[first_part(&invoice)]);
    let movement = bench.movement(1);
    let err = service::bank::confirm_payment(
        &mut bench.db,
        Actor::Gui,
        movement,
        invoice.id,
        &SeenMatch {
            kind: MatchKind::VsOnly,
            ..exact_match(&invoice)
        },
        date(2026, 11, 19),
    )
    .expect_err("booked on 20 November");
    assert_eq!(err.issues(), [Issue::new(IssueCode::DateOrder, "paid_on")]);
    assert_eq!(bench.count("bank_payment_links"), 0);
    assert_eq!(bench.invoice(invoice.id).status, InvoiceStatus::Issued);
}

/// Euros cannot be added to korunas, so such a payment is not linked at all.
#[test]
fn a_payment_in_another_currency_cannot_be_linked() {
    let mut bench = Bench::connected();
    let invoice = bench.issue("8500.00", issued_on());
    let euro = bench.add_account(NewBankAccount {
        currency: Currency::Eur,
        ..demo_account()
    });
    bench.connect_account(euro);
    bench.account = euro;
    bench.bank.push_ok(answer_for(
        ACCOUNT,
        IBAN,
        "EUR",
        &[row(1, "2026-12-10", "8500.00")
            .text(14, "EUR")
            .vs(&vs(&invoice))],
    ));
    bench.sync_now().expect("sync");
    let err = bench
        .confirm(1, invoice.id, MatchKind::VsOnly)
        .expect_err("another currency");
    assert_eq!(err.code(), "bank_movement_other_currency");
    assert_eq!(bench.count("bank_payment_links"), 0);
    assert_eq!(bench.invoice(invoice.id).status, InvoiceStatus::Issued);
}

// --- Marked paid by hand ---------------------------------------------------------

#[test]
fn an_invoice_marked_by_hand_counts_whole_on_the_day_entered() {
    let mut bench = Bench::unconnected();
    let invoice = bench.issue("8500.00", issued_on());
    mark_paid(&mut bench, invoice.id, date(2026, 11, 25));
    assert_eq!(month_income(&mut bench, date(2026, 11, 30)), czk("8500"));
    assert_eq!(month_income(&mut bench, date(2026, 12, 15)), Amount::ZERO);
    assert_eq!(year_income(&mut bench, 2026), czk("8500"));
    assert_eq!(unpaid(&mut bench), Amount::ZERO);
}

#[test]
fn linking_the_payment_later_moves_the_income_to_the_booking_day() {
    let mut bench = Bench::connected();
    let invoice = bench.issue("8500.00", issued_on());
    mark_paid(&mut bench, invoice.id, date(2026, 12, 1));
    bench.sync(&[row(1, "2026-11-30", "8500.00").vs(&vs(&invoice))]);
    bench
        .confirm(1, invoice.id, MatchKind::AlreadyPaid)
        .expect("link");
    assert_eq!(month_income(&mut bench, date(2026, 11, 30)), czk("8500"));
    assert_eq!(month_income(&mut bench, date(2026, 12, 15)), Amount::ZERO);
    assert_eq!(year_income(&mut bench, 2026), czk("8500"), "counted once");
    assert_eq!(settled(&mut bench, invoice.id), json!([850_000, 0, false]));
}

// --- Reversals ----------------------------------------------------------------------

/// An invoice paid by the bank on 10 December and taken back on the 14th.
fn paid_and_reversed(bench: &mut Bench) -> Invoice {
    let invoice = bench.issue("8500.00", issued_on());
    let payment = row(1, "2026-12-10", "8500.00").vs(&vs(&invoice)).order(500);
    bench.sync(std::slice::from_ref(&payment));
    bench
        .confirm(1, invoice.id, MatchKind::Exact)
        .expect("confirm");
    assert_eq!(year_income(bench, 2026), czk("8500"));
    bench.sync(&[payment, row(2, "2026-12-14", "-8500.00").order(500)]);
    bench.invoice(invoice.id)
}

#[test]
fn a_reversed_payment_is_no_income_and_the_invoice_is_owed_again() {
    let mut bench = Bench::connected();
    let invoice = paid_and_reversed(&mut bench);
    assert_eq!(invoice.status, InvoiceStatus::Paid, "status only moves on");
    assert_eq!(month_income(&mut bench, date(2026, 12, 15)), Amount::ZERO);
    assert_eq!(year_income(&mut bench, 2026), Amount::ZERO);
    assert_eq!(unpaid(&mut bench), czk("8500"));
    assert_eq!(settled(&mut bench, invoice.id), json!([0, 850_000, true]));
}

/// Closing the notice about the reversal changes no money.
#[test]
fn a_closed_reversal_notice_does_not_bring_the_income_back() {
    let mut bench = Bench::connected();
    let invoice = paid_and_reversed(&mut bench);
    let id = bench.movement(1);
    service::bank::set_dismissed(&mut bench.db, Actor::Gui, &[id], true).expect("close");
    assert_eq!(year_income(&mut bench, 2026), Amount::ZERO);
    assert_eq!(settled(&mut bench, invoice.id), json!([0, 850_000, true]));
}

/// The customer pays again: one click links it, on its own booking day.
#[test]
fn a_new_payment_after_a_reversal_settles_the_invoice() {
    let mut bench = Bench::connected();
    let invoice = paid_and_reversed(&mut bench);
    bench.clock.set(utc(2027, 1, 20, 12, 0, 0));
    bench.sync(&[row(3, "2027-01-08", "8500.00").vs(&vs(&invoice))]);
    bench
        .confirm(3, invoice.id, MatchKind::AlreadyPaid)
        .expect("link");
    assert_eq!(year_income(&mut bench, 2026), Amount::ZERO);
    assert_eq!(year_income(&mut bench, 2027), czk("8500"));
    assert_eq!(settled(&mut bench, invoice.id), json!([850_000, 0, false]));
}

#[test]
fn a_reversed_part_payment_leaves_the_whole_invoice_open() {
    let mut bench = Bench::connected();
    let invoice = partly_paid(&mut bench);
    bench.sync(&[
        first_part(&invoice),
        row(2, "2026-11-23", "-5000.00").order(500),
    ]);
    assert_eq!(
        bench.invoice(invoice.id).status,
        InvoiceStatus::PartiallyPaid
    );
    assert_eq!(year_income(&mut bench, 2026), Amount::ZERO);
    assert_eq!(settled(&mut bench, invoice.id), json!([0, 850_000, true]));

    // The whole amount is expected again and completes the invoice.
    bench.sync(&[row(3, "2026-12-10", "8500.00").vs(&vs(&invoice))]);
    bench
        .confirm(3, invoice.id, MatchKind::Exact)
        .expect("confirm");
    assert_eq!(bench.invoice(invoice.id).status, InvoiceStatus::Paid);
    assert_eq!(settled(&mut bench, invoice.id), json!([850_000, 0, false]));
}

// --- What asks for the money and what leaves the app ---------------------------------------

/// The QR code on the invoice carries the whole total, so the text for the
/// rest must not point to it.
#[test]
fn the_reminder_asks_for_the_rest() {
    let mut bench = Bench::connected();
    let invoice = partly_paid(&mut bench);
    let today = bench.today();
    let text = service::documents::reminder_text(&mut bench.db, invoice.id, today).expect("text");
    assert!(text.body.contains("3 500,00 Kč"), "{}", text.body);
    assert!(!text.body.contains("8 500"), "{}", text.body);
    assert!(!text.body.contains("QR"), "{}", text.body);
}

#[test]
fn the_english_reminder_asks_for_the_rest() {
    let mut bench = Bench::connected();
    let data = ContactData {
        language: splatno_core::domain::language::Language::English,
        ..bench.customer.data.clone()
    };
    service::contacts::update_contact(&mut bench.db, Actor::Gui, bench.customer.id, data)
        .expect("language");
    let invoice = partly_paid(&mut bench);
    let today = bench.today();
    let text = service::documents::reminder_text(&mut bench.db, invoice.id, today).expect("text");
    assert!(text.body.starts_with("Hello"), "{}", text.body);
    assert!(text.body.contains("3,500.00"), "{}", text.body);
    assert!(!text.body.contains("8,500"), "{}", text.body);
    assert!(!text.body.contains("QR"), "{}", text.body);
}

#[test]
fn the_invoice_table_of_the_export_has_the_received_amount() {
    let mut bench = Bench::connected();
    let part = partly_paid(&mut bench);
    let open = bench.issue("100.00", issued_on());
    let parent = tempfile::tempdir().expect("tempdir");
    let report =
        export::export_all(&mut bench.db, Actor::Cli, parent.path(), noon()).expect("export");
    let csv = std::fs::read_to_string(report.path.join("invoices.csv")).expect("csv");
    let mut lines = csv.lines();
    let header: Vec<&str> = lines.next().expect("header").split(',').collect();
    let column = |name: &str| header.iter().position(|cell| *cell == name);
    let (total, received) = (column("total"), column("received"));
    assert!(received.is_some(), "{header:?}");
    let rows: Vec<Vec<&str>> = lines.map(|line| line.split(',').collect()).collect();
    for (invoice, expected) in [(&part, ["8500.00", "5000.00"]), (&open, ["100.00", "0.00"])] {
        let number = invoice.number.as_deref().expect("number");
        let row = rows.iter().find(|row| row[1] == number).expect("row");
        let cells = [total, received].map(|at| row[at.expect("column")]);
        assert_eq!(cells, expected, "{number}");
    }
}
