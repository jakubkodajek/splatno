//! Matching downloaded payments to invoices and confirming them.

mod common;

use std::sync::{Arc, Barrier};
use std::thread;

use chrono::NaiveDate;
use common::bank::*;
use common::*;
use rusqlite::types::Value;
use splatno_core::domain::actor::Actor;
use splatno_core::domain::invoice::{Invoice, InvoiceStatus};
use splatno_core::domain::payment_match::{CheckReason, MatchKind};
use splatno_core::domain::profile::NewBankAccount;
use splatno_core::error::{Issue, IssueCode};
use splatno_core::money::Currency;
use splatno_core::service::bank::{self, BankOverview, InvoiceCandidate, PaymentSuggestion};
use splatno_core::{Database, service};
use uuid::Uuid;

/// The usual invoice date; payments in these tests come later.
fn issued_on() -> NaiveDate {
    date(2026, 12, 1)
}

fn vs(invoice: &Invoice) -> String {
    invoice.variable_symbol.clone().expect("variable symbol")
}

/// An incoming payment of 8 500 CZK booked on 10 December.
fn paid(id: u64) -> Row {
    row(id, "2026-12-10", "8500.00")
}

fn suggestion(overview: &BankOverview, movement: i64) -> Option<&PaymentSuggestion> {
    overview
        .suggestions
        .iter()
        .find(|s| s.movement.id == movement)
}

/// The candidates of a movement as (invoice, kind, reasons).
fn candidates(bench: &mut Bench, bank_ref: u64) -> Vec<(Uuid, MatchKind, Vec<CheckReason>)> {
    let movement = bench.movement(bank_ref);
    suggestion(&bench.overview(), movement)
        .map(|s| s.candidates.as_slice())
        .unwrap_or_default()
        .iter()
        .map(|c: &InvoiceCandidate| (c.invoice_id, c.kind, c.reasons.clone()))
        .collect()
}

/// The kind of the only candidate, or `None` without a suggestion.
fn only_kind(bench: &mut Bench, bank_ref: u64) -> Option<MatchKind> {
    let found = candidates(bench, bank_ref);
    assert!(found.len() <= 1, "{found:?}");
    found.first().map(|(_, kind, _)| *kind)
}

/// Asserts that the movement is listed without a suggestion; returns its
/// (reversed, number and status of the hinted invoice).
fn unmatched(bench: &mut Bench, bank_ref: u64) -> (bool, Option<(String, InvoiceStatus)>) {
    let movement = bench.movement(bank_ref);
    let overview = bench.overview();
    assert!(suggestion(&overview, movement).is_none(), "{overview:?}");
    let entry = overview
        .unmatched
        .iter()
        .find(|u| u.movement.id == movement)
        .expect("listed as unmatched");
    let hint = entry
        .vs_invoice
        .as_ref()
        .map(|h| (h.number.clone(), h.status));
    (entry.reversed, hint)
}

fn conflict(result: splatno_core::Result<()>) -> &'static str {
    result.expect_err("must be refused").code()
}

// --- AC-23, rule 1: variable symbol, amount and currency agree --------------------

#[test]
fn one_full_agreement_is_exact() {
    let mut bench = Bench::connected();
    let invoice = bench.issue("8500.00", issued_on());
    let report = bench.sync(&[paid(1).vs(&vs(&invoice)).text(10, "Odběratel s.r.o.")]);
    assert_eq!((report.exact, report.to_check), (1, 0));

    let overview = bench.overview();
    assert!(overview.connected);
    assert!(overview.unmatched.is_empty());
    assert_eq!(overview.suggestions.len(), 1);
    let movement = &overview.suggestions[0].movement;
    assert_eq!(movement.booked_on, date(2026, 12, 10));
    assert_eq!(movement.amount.minor(), 850_000);
    assert_eq!(movement.currency, "CZK");
    assert_eq!(
        overview.suggestions[0].candidates,
        [InvoiceCandidate {
            invoice_id: invoice.id,
            number: "20260001".into(),
            customer_name: "Odběratel s.r.o.".into(),
            total: invoice.totals.total,
            expected: invoice.totals.total,
            currency: Currency::Czk,
            status: InvoiceStatus::Issued,
            due_date: Some(date(2026, 12, 15)),
            kind: MatchKind::Exact,
            reasons: vec![],
        }]
    );
}

#[test]
fn leading_zeros_of_the_symbol_do_not_matter() {
    let mut bench = Bench::connected();
    let invoice = bench.issue("8500.00", issued_on());
    bench.sync(&[paid(1).vs(&format!("00{}", vs(&invoice)))]);
    assert_eq!(only_kind(&mut bench, 1), Some(MatchKind::Exact));
}

#[test]
fn payment_on_the_issue_day_is_exact() {
    let mut bench = Bench::connected();
    let invoice = bench.issue("8500.00", date(2026, 12, 10));
    bench.sync(&[paid(1).vs(&vs(&invoice))]);
    assert_eq!(only_kind(&mut bench, 1), Some(MatchKind::Exact));
}

#[test]
fn payment_before_the_issue_day_needs_a_check() {
    let mut bench = Bench::connected();
    let invoice = bench.issue("8500.00", date(2026, 12, 11));
    let report = bench.sync(&[paid(1).vs(&vs(&invoice))]);
    assert_eq!((report.exact, report.to_check), (0, 1));
    assert_eq!(
        candidates(&mut bench, 1),
        [(invoice.id, MatchKind::Check, vec![CheckReason::BeforeIssue])]
    );
}

#[test]
fn partially_paid_invoice_is_still_open() {
    let mut bench = Bench::connected();
    let invoice = bench.issue("8500.00", issued_on());
    bench.set_status(invoice.id, "partially_paid");
    bench.sync(&[paid(1).vs(&vs(&invoice))]);
    assert_eq!(only_kind(&mut bench, 1), Some(MatchKind::Exact));
}

#[test]
fn several_invoices_with_one_symbol_need_a_check() {
    let mut bench = Bench::connected();
    let invoice = bench.issue("8500.00", issued_on());
    let twin = bench.copy_invoice(invoice.id, "D20260001", "");
    bench.sync(&[paid(1).vs(&vs(&invoice))]);
    let mut found = candidates(&mut bench, 1);
    found.sort_by_key(|(id, _, _)| *id != invoice.id);
    let reasons = vec![CheckReason::SeveralInvoices];
    assert_eq!(
        found,
        [
            (invoice.id, MatchKind::Check, reasons.clone()),
            (twin, MatchKind::Check, reasons),
        ]
    );
}

/// The customer pays twice.
#[test]
fn paying_twice_needs_a_check_and_leaves_one_payment_over() {
    let mut bench = Bench::connected();
    let invoice = bench.issue("8500.00", issued_on());
    let report = bench.sync(&[paid(1).vs(&vs(&invoice)), paid(2).vs(&vs(&invoice))]);
    assert_eq!((report.exact, report.to_check), (0, 2));
    let expected = [(
        invoice.id,
        MatchKind::Check,
        vec![CheckReason::SeveralMovements],
    )];
    assert_eq!(candidates(&mut bench, 1), expected);
    assert_eq!(candidates(&mut bench, 2), expected);

    bench
        .confirm(1, invoice.id, MatchKind::Check)
        .expect("confirm one");
    assert_eq!(
        unmatched(&mut bench, 2),
        (false, Some(("20260001".into(), InvoiceStatus::Paid)))
    );
}

// --- AC-23, rule 2: marked paid by hand ---------------------------------------------

/// AC-25: confirming only links; the day entered by hand stays.
#[test]
fn invoice_paid_by_hand_is_only_linked() {
    let mut bench = Bench::connected();
    let invoice = bench.issue("8500.00", issued_on());
    service::invoices::mark_paid(
        &mut bench.db,
        Actor::Gui,
        invoice.id,
        date(2026, 12, 9),
        date(2026, 12, 9),
    )
    .expect("by hand");
    bench.sync(&[paid(1).vs(&vs(&invoice))]);
    assert_eq!(only_kind(&mut bench, 1), Some(MatchKind::AlreadyPaid));

    let before = bench.invoice(invoice.id);
    bench
        .confirm(1, invoice.id, MatchKind::AlreadyPaid)
        .expect("link");
    assert_eq!(
        bench.invoice(invoice.id),
        before,
        "the invoice is untouched"
    );
    assert_eq!(before.paid_at, Some(date(2026, 12, 9)));
    let marks = bench
        .audit("invoice", invoice.id)
        .iter()
        .filter(|e| e.action == "mark_paid")
        .count();
    assert_eq!(marks, 1, "only the one made by hand");
    let payments = bank::invoice_payments(&mut bench.db, Actor::Gui, invoice.id).expect("payments");
    assert_eq!(payments.linked.len(), 1);
    assert!(bench.overview().suggestions.is_empty());
}

// --- AC-23, rule 3: only the symbol agrees ----------------------------------------------

#[test]
fn another_amount_agrees_on_the_symbol_only() {
    let mut bench = Bench::connected();
    let invoice = bench.issue("8500.00", issued_on());
    // One haléř off is another amount.
    let report = bench.sync(&[row(1, "2026-12-10", "8499.99").vs(&vs(&invoice))]);
    assert_eq!((report.exact, report.to_check), (0, 1));
    assert_eq!(
        candidates(&mut bench, 1),
        [(invoice.id, MatchKind::VsOnly, vec![])]
    );
}

#[test]
fn two_instalments_end_with_one_payment_date() {
    let mut bench = Bench::connected();
    let invoice = bench.issue("8500.00", issued_on());
    bench.sync(&[
        row(1, "2026-12-08", "5000.00").vs(&vs(&invoice)),
        row(2, "2026-12-12", "3500.00").vs(&vs(&invoice)),
    ]);
    assert_eq!(only_kind(&mut bench, 1), Some(MatchKind::VsOnly));
    assert_eq!(only_kind(&mut bench, 2), Some(MatchKind::VsOnly));

    // One of them is a part payment.
    bench
        .confirm(2, invoice.id, MatchKind::VsOnly)
        .expect("confirm");
    let open = bench.invoice(invoice.id);
    assert_eq!(open.status, InvoiceStatus::PartiallyPaid);
    assert_eq!(open.paid_at, None);
    // The other one is now exactly the rest. Confirming it pays the invoice
    // on its own booking day, although it came first.
    assert_eq!(only_kind(&mut bench, 1), Some(MatchKind::Exact));
    bench
        .confirm(1, invoice.id, MatchKind::Exact)
        .expect("confirm the rest");
    let paid = bench.invoice(invoice.id);
    assert_eq!(paid.status, InvoiceStatus::Paid);
    assert_eq!(paid.paid_at, Some(date(2026, 12, 8)));
    let payments = bank::invoice_payments(&mut bench.db, Actor::Gui, invoice.id).expect("payments");
    assert_eq!(payments.linked.len(), 2);
}

#[test]
fn a_euro_payment_never_matches_a_koruna_invoice_exactly() {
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
        &[
            paid(1).text(14, "EUR").vs(&vs(&invoice)),
            paid(2).text(14, "EUR"),
        ],
    ));
    bench.sync_now().expect("sync");
    assert_eq!(only_kind(&mut bench, 1), Some(MatchKind::VsOnly));
    let movement = bench.movement(1);
    let overview = bench.overview();
    let found = suggestion(&overview, movement).expect("suggestion");
    assert_eq!(found.movement.currency, "EUR");
    assert_eq!(found.candidates[0].currency, Currency::Czk);
    // Without a symbol the same number in another currency means nothing.
    assert_eq!(unmatched(&mut bench, 2), (false, None));
}

// --- AC-23, rule 4: no usable symbol ----------------------------------------------------------

#[test]
fn without_a_usable_symbol_the_amount_is_a_hint() {
    let mut bench = Bench::connected();
    let invoice = bench.issue("8500.00", issued_on());
    bench.sync(&[
        paid(1),
        paid(2).vs("0000"),
        paid(3).vs("20260001A"),
        // Belongs to no invoice.
        paid(4).vs("7777"),
        row(5, "2026-12-10", "8500.01"),
    ]);
    for bank_ref in 1..=4 {
        assert_eq!(
            candidates(&mut bench, bank_ref),
            [(invoice.id, MatchKind::AmountOnly, vec![])],
            "movement {bank_ref}"
        );
    }
    assert_eq!(unmatched(&mut bench, 5), (false, None));
}

#[test]
fn monthly_invoices_of_one_amount_are_listed_oldest_due_first() {
    let mut bench = Bench::connected();
    // Issued in this order, due in another.
    let mut due: Vec<(u32, Uuid)> = [30, 5, 25, 10, 20, 15]
        .into_iter()
        .map(|days| (days, bench.issue_due_in("8500.00", issued_on(), days).id))
        .collect();
    // Issued after the payment, so it cannot be what was paid.
    bench.issue_due_in("8500.00", date(2026, 12, 11), 0);
    due.sort();
    bench.sync(&[paid(1)]);
    let expected: Vec<_> = due
        .into_iter()
        .take(5)
        .map(|(_, id)| (id, MatchKind::AmountOnly, vec![]))
        .collect();
    assert_eq!(candidates(&mut bench, 1), expected);
}

/// The symbol names an invoice that is not waiting for money, so guessing
/// another one by the amount would be wrong.
#[test]
fn a_symbol_of_a_settled_invoice_is_a_hint_not_a_guess() {
    let mut bench = Bench::connected();
    let cancelled = bench.issue("8500.00", issued_on());
    bench.set_status(cancelled.id, "cancelled");
    bench.issue("8500.00", issued_on());
    bench.sync(&[paid(1).vs(&vs(&cancelled))]);
    assert_eq!(
        unmatched(&mut bench, 1),
        (false, Some(("20260001".into(), InvoiceStatus::Cancelled)))
    );
}

/// The bank's limit is 10 digits. Cutting a longer text could turn it into
/// the symbol of another invoice, which one click would then mark paid.
#[test]
fn a_symbol_longer_than_the_limit_is_not_cut_into_another_one() {
    let mut bench = Bench::connected();
    let invoice = bench.issue("8500.00", issued_on());
    // The first 20 characters are the invoice's symbol with leading zeros.
    let too_long = format!("{:0>20}99", vs(&invoice));
    bench.sync(&[paid(1).vs(&too_long)]);
    assert_eq!(only_kind(&mut bench, 1), Some(MatchKind::AmountOnly));
}

// --- AC-23: what never matches --------------------------------------------------------------------

#[test]
fn drafts_credit_notes_and_empty_invoices_never_match() {
    let mut bench = Bench::connected();
    let invoice = bench.issue("8500.00", issued_on());
    bench.copy_invoice(
        invoice.id,
        "D1",
        &format!(
            "kind = 'credit_note', original_invoice_id = '{}'",
            invoice.id
        ),
    );
    bench.copy_invoice(invoice.id, "D2", "total_minor = 0");
    bench.set_status(invoice.id, "cancelled");
    bench.draft("8500.00", issued_on(), 14);
    bench.sync(&[paid(1)]);
    assert_eq!(unmatched(&mut bench, 1), (false, None));
    let movement = bench.movement(1);
    let assignable: Vec<_> = bank::assignable_invoices(&mut bench.db, Actor::Gui, movement)
        .expect("assignable")
        .into_iter()
        .map(|c| c.number)
        .filter(|number| number != "D2")
        .collect();
    assert_eq!(assignable, Vec::<String>::new());
}

#[test]
fn outgoing_movements_are_not_listed() {
    let mut bench = Bench::connected();
    let invoice = bench.issue("8500.00", issued_on());
    bench.sync(&[row(1, "2026-12-10", "-8500.00").vs(&vs(&invoice))]);
    let overview = bench.overview();
    assert!(overview.suggestions.is_empty());
    assert!(overview.unmatched.is_empty());
    assert_eq!(
        conflict(bench.confirm(1, invoice.id, MatchKind::Manual)),
        "bank_movement_not_incoming"
    );
}

// --- AC-23: reversals ---------------------------------------------------------------------------------

#[test]
fn a_reversed_payment_is_not_suggested() {
    let mut bench = Bench::connected();
    let invoice = bench.issue("8500.00", issued_on());
    bench.sync(&[
        paid(1).vs(&vs(&invoice)).order(500),
        row(2, "2026-12-11", "-8500.00").order(500),
    ]);
    assert!(unmatched(&mut bench, 1).0, "shown as reversed");
    assert_eq!(
        conflict(bench.confirm(1, invoice.id, MatchKind::Exact)),
        "bank_movement_reversed"
    );
    assert_eq!(bench.invoice(invoice.id).status, InvoiceStatus::Issued);
}

#[test]
fn a_reversal_takes_back_one_movement() {
    let mut bench = Bench::connected();
    let invoice = bench.issue("8500.00", issued_on());
    // Sent, returned and sent again under one order.
    bench.sync(&[
        paid(1).vs(&vs(&invoice)).order(500),
        row(2, "2026-12-11", "-8500.00").order(500),
        row(3, "2026-12-12", "8500.00").vs(&vs(&invoice)).order(500),
    ]);
    assert!(unmatched(&mut bench, 1).0);
    assert_eq!(only_kind(&mut bench, 3), Some(MatchKind::Exact));
}

/// Movements pair one to one, in booking order.
#[test]
fn reversals_pair_one_to_one() {
    let mut bench = Bench::connected();
    let invoice = bench.issue("8500.00", issued_on());
    let rows = [
        paid(1).vs(&vs(&invoice)).order(500),
        paid(2).vs(&vs(&invoice)).order(500),
        row(3, "2026-12-11", "-8500.00").order(500),
    ];
    bench.sync(&rows);
    assert!(unmatched(&mut bench, 1).0, "the earlier one is taken back");
    assert_eq!(only_kind(&mut bench, 2), Some(MatchKind::Exact));

    let [first, second, back] = rows;
    let back_again = row(4, "2026-12-12", "-8500.00").order(500);
    bench.sync(&[first, second, back, back_again]);
    assert!(unmatched(&mut bench, 1).0);
    assert!(unmatched(&mut bench, 2).0, "both are taken back");
}

#[test]
fn only_an_opposite_amount_in_the_same_order_is_a_reversal() {
    let mut bench = Bench::connected();
    let invoices: Vec<_> = ["100.00", "200.00", "300.00"]
        .map(|total| bench.issue(total, issued_on()))
        .into();
    bench.sync(&[
        // A fee of the same order.
        row(1, "2026-12-10", "100.00")
            .vs(&vs(&invoices[0]))
            .order(1),
        row(11, "2026-12-10", "-10.00").order(1),
        // The opposite amount in another order.
        row(2, "2026-12-10", "200.00")
            .vs(&vs(&invoices[1]))
            .order(2),
        row(12, "2026-12-10", "-200.00").order(3),
        // No order at all.
        row(3, "2026-12-10", "300.00").vs(&vs(&invoices[2])),
        row(13, "2026-12-10", "-300.00"),
    ]);
    for bank_ref in 1..=3 {
        assert_eq!(
            only_kind(&mut bench, bank_ref),
            Some(MatchKind::Exact),
            "movement {bank_ref}"
        );
    }
}

/// Status only moves forward, so the user is told instead.
#[test]
fn a_reversal_after_confirming_is_reported() {
    let mut bench = Bench::connected();
    let invoice = bench.issue("8500.00", issued_on());
    let payment = paid(1).vs(&vs(&invoice)).order(500);
    bench.sync(std::slice::from_ref(&payment));
    bench
        .confirm(1, invoice.id, MatchKind::Exact)
        .expect("confirm");
    assert!(bench.overview().reversed_payments.is_empty());

    bench.sync(&[payment, row(2, "2026-12-14", "-8500.00").order(500)]);
    let reversed = bench.overview().reversed_payments;
    assert_eq!(reversed.len(), 1);
    assert_eq!(reversed[0].invoice_id, invoice.id);
    assert_eq!(reversed[0].number, "20260001");
    assert_eq!(reversed[0].movement.id, bench.movement(1));
    assert_eq!(bench.invoice(invoice.id).status, InvoiceStatus::Paid);
}

// --- AC-14, AC-15, AC-24: confirming ----------------------------------------------------------------------

/// Every column of the invoice row, in order.
fn invoice_row(bench: &Bench, id: Uuid) -> Vec<(String, Value)> {
    let mut stmt = bench
        .db
        .conn()
        .prepare("SELECT * FROM invoices WHERE id = ?1")
        .expect("prepare");
    let names: Vec<String> = stmt.column_names().map(str::to_owned).collect();
    stmt.query_row([id.to_string()], |r| {
        names
            .iter()
            .enumerate()
            .map(|(i, name)| Ok((name.clone(), r.get(i)?)))
            .collect()
    })
    .expect("row")
}

#[test]
fn confirming_pays_on_the_booking_day_and_changes_nothing_else() {
    let mut bench = Bench::connected();
    let invoice = bench.issue("8500.00", issued_on());
    bench.sync(&[paid(1).vs(&vs(&invoice))]);
    let before = invoice_row(&bench, invoice.id);
    let pdf = service::documents::issued_pdf(&mut bench.db, invoice.id).expect("pdf");
    bench
        .confirm(1, invoice.id, MatchKind::Exact)
        .expect("confirm");

    let paid = bench.invoice(invoice.id);
    assert_eq!(paid.status, InvoiceStatus::Paid);
    assert_eq!(paid.paid_at, Some(date(2026, 12, 10)), "the booking day");
    let changed: Vec<String> = invoice_row(&bench, invoice.id)
        .into_iter()
        .zip(before)
        .filter(|(now, before)| now != before)
        .map(|((name, _), _)| name)
        .collect();
    for name in &changed {
        assert!(
            ["status", "paid_at", "updated_at"].contains(&name.as_str()),
            "{name} changed"
        );
    }
    // Reading the PDF checks its stored hash.
    assert_eq!(
        service::documents::issued_pdf(&mut bench.db, invoice.id).expect("pdf"),
        pdf
    );

    // The movement moved from the suggestions to the invoice.
    let overview = bench.overview();
    assert!(overview.suggestions.is_empty() && overview.unmatched.is_empty());
    let movement = bench.movement(1);
    let payments = bank::invoice_payments(&mut bench.db, Actor::Gui, invoice.id).expect("payments");
    assert_eq!(payments.linked.len(), 1);
    assert_eq!(payments.linked[0].movement.id, movement);
    assert!(payments.suggestions.is_empty());
}

#[test]
fn confirming_is_audited_on_the_invoice_and_the_movement() {
    let mut bench = Bench::connected();
    let invoice = bench.issue("8500.00", issued_on());
    bench.sync(&[paid(1).vs(&vs(&invoice)).text(10, "Pavel Demo")]);
    bench
        .confirm(1, invoice.id, MatchKind::Exact)
        .expect("confirm");
    let movement = bench.movement(1);

    let history = bench.audit("invoice", invoice.id);
    let entry = history.last().expect("entry");
    assert_eq!(
        (entry.action.as_str(), entry.actor),
        ("mark_paid", Actor::Gui)
    );
    assert_eq!(
        entry.diff,
        serde_json::json!({
            "paid_on": "2026-12-10", "source": "bank", "movement_id": movement
        })
    );
    let history = bench.audit("bank_movement", movement);
    let entry = history.last().expect("entry");
    assert_eq!((entry.action.as_str(), entry.actor), ("assign", Actor::Gui));
    assert_eq!(
        entry.diff,
        serde_json::json!({ "invoice_id": invoice.id, "kind": "exact" })
    );
}

/// Marking paid by hand keeps its audit format.
#[test]
fn marking_paid_by_hand_is_audited_as_before() {
    let mut bench = Bench::unconnected();
    let invoice = bench.issue("8500.00", issued_on());
    service::invoices::mark_paid(
        &mut bench.db,
        Actor::Gui,
        invoice.id,
        date(2026, 12, 9),
        date(2026, 12, 9),
    )
    .expect("by hand");
    let history = bench.audit("invoice", invoice.id);
    assert_eq!(
        history.last().map(|e| e.diff.clone()),
        Some(serde_json::json!({ "paid_on": "2026-12-09" }))
    );
}

#[test]
fn impossible_confirmations_have_their_codes() {
    let mut bench = Bench::connected();
    let invoice = bench.issue("8500.00", issued_on());
    let cancelled = bench.issue("100.00", issued_on());
    bench.set_status(cancelled.id, "cancelled");
    let draft = bench.draft("8500.00", issued_on(), 14);
    let credit_note = bench.copy_invoice(
        invoice.id,
        "D1",
        &format!(
            "kind = 'credit_note', original_invoice_id = '{}'",
            invoice.id
        ),
    );
    bench.sync(&[paid(1).vs(&vs(&invoice)), paid(2)]);

    let unknown_movement = bank::confirm_payment(
        &mut bench.db,
        Actor::Gui,
        999,
        invoice.id,
        MatchKind::Exact,
        &[],
        date(2026, 12, 15),
    );
    assert_eq!(conflict(unknown_movement), "not_found");
    assert_eq!(
        conflict(bench.confirm(1, Uuid::nil(), MatchKind::Exact)),
        "not_found"
    );
    for id in [cancelled.id, draft.id, credit_note] {
        assert_eq!(
            conflict(bench.confirm(1, id, MatchKind::Manual)),
            "invoice_not_payable"
        );
    }
    assert_eq!(bench.count("bank_payment_links"), 0);

    bench
        .confirm(1, invoice.id, MatchKind::Exact)
        .expect("confirm");
    let second = bench.issue("8500.00", issued_on());
    assert_eq!(
        conflict(bench.confirm(1, second.id, MatchKind::Manual)),
        "bank_movement_assigned"
    );
    assert_eq!(bench.count("bank_payment_links"), 1);
}

// --- AC-26: the view was out of date ---------------------------------------------------------------------------

#[test]
fn a_kind_that_changed_since_it_was_shown_is_refused() {
    let mut bench = Bench::connected();
    let invoice = bench.issue("8500.00", issued_on());
    bench.sync(&[paid(1).vs(&vs(&invoice))]);
    let audit_before = |bench: &Bench| bench.count("audit_log");

    // A second payment arrives while the first screen is still open.
    bench.sync(&[paid(1).vs(&vs(&invoice)), paid(2).vs(&vs(&invoice))]);
    let entries = audit_before(&bench);
    assert_eq!(
        conflict(bench.confirm(1, invoice.id, MatchKind::Exact)),
        "bank_match_changed"
    );
    assert_eq!(bench.invoice(invoice.id).status, InvoiceStatus::Issued);
    assert_eq!(bench.count("bank_payment_links"), 0);
    assert_eq!(audit_before(&bench), entries, "nothing happened");

    // The invoice is marked paid by hand in between.
    service::invoices::mark_paid(
        &mut bench.db,
        Actor::Gui,
        invoice.id,
        date(2026, 12, 9),
        date(2026, 12, 9),
    )
    .expect("by hand");
    assert_eq!(
        conflict(bench.confirm(1, invoice.id, MatchKind::Check)),
        "bank_match_changed"
    );
    assert_eq!(bench.invoice(invoice.id).paid_at, Some(date(2026, 12, 9)));
}

/// A second payment arrived since the user looked: still "check", but for
/// another reason, and confirming cannot be taken back.
#[test]
fn new_reasons_since_it_was_shown_are_refused() {
    let mut bench = Bench::connected();
    let invoice = bench.issue("8500.00", date(2026, 12, 12));
    let payment = |id| paid(id).vs(&vs(&invoice));
    let shown = |bench: &mut Bench| {
        let movement = bench.movement(1);
        let overview = bench.overview();
        let suggestion = suggestion(&overview, movement).expect("suggestion");
        suggestion.candidates[0].clone()
    };
    bench.sync(&[payment(1)]);
    let seen = shown(&mut bench);
    assert_eq!(seen.reasons, [CheckReason::BeforeIssue]);

    bench.sync(&[payment(1), payment(2)]);
    let now = shown(&mut bench);
    assert_eq!((seen.kind, now.kind), (MatchKind::Check, MatchKind::Check));
    assert_ne!(seen.reasons, now.reasons);
    let result = bench.confirm_seen(1, &seen);
    assert_eq!(bench.count("bank_payment_links"), 0, "a link is final");
    assert_eq!(conflict(result), "bank_match_changed");
    assert_eq!(bench.invoice(invoice.id).status, InvoiceStatus::Issued);
    // Having seen the new reasons, the user may confirm.
    bench.confirm_seen(1, &now).expect("nothing changed since");
}

#[test]
fn of_two_simultaneous_confirmations_one_wins() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("splatno.db");
    let mut bench = Bench::connected_at(&path);
    let invoice = bench.issue("8500.00", issued_on());
    bench.sync(&[paid(1).vs(&vs(&invoice))]);
    let movement = bench.movement(1);

    let start = Arc::new(Barrier::new(2));
    let clicks: Vec<_> = (0..2)
        .map(|_| {
            let (path, start, id) = (path.clone(), Arc::clone(&start), invoice.id);
            thread::spawn(move || {
                let mut db = Database::open(&path).expect("open in thread");
                start.wait();
                bank::confirm_payment(
                    &mut db,
                    Actor::Gui,
                    movement,
                    id,
                    MatchKind::Exact,
                    &[],
                    date(2026, 12, 15),
                )
                .map_err(|error| error.code())
            })
        })
        .collect();
    let mut results: Vec<_> = clicks
        .into_iter()
        .map(|click| click.join().expect("thread"))
        .collect();
    results.sort();
    assert_eq!(results, [Ok(()), Err("bank_movement_assigned")]);
    assert_eq!(bench.count("bank_payment_links"), 1);
    let marks = bench
        .audit("invoice", invoice.id)
        .iter()
        .filter(|e| e.action == "mark_paid")
        .count();
    assert_eq!(marks, 1);
    drop(bench); // closes the file before the folder goes (Windows)
}

// --- AC-27: reject and dismiss ------------------------------------------------------------------------------------

#[test]
fn a_rejected_pair_does_not_come_back() {
    let mut bench = Bench::connected();
    let invoice = bench.issue("8500.00", issued_on());
    let rows = [paid(1).vs(&vs(&invoice))];
    bench.sync(&rows);
    let movement = bench.movement(1);
    bank::reject_match(&mut bench.db, Actor::Gui, movement, invoice.id).expect("reject");
    let report = bench.sync(&rows);
    assert_eq!((report.exact, report.to_check), (0, 0));
    unmatched(&mut bench, 1);
    let audit = bench.audit("bank_movement", movement);
    assert_eq!(audit.len(), 1);
    assert!(
        audit[0].diff.to_string().contains(&invoice.id.to_string()),
        "{audit:?}"
    );
    // The user may still change his mind and assign it by hand.
    bench
        .confirm(1, invoice.id, MatchKind::Manual)
        .expect("assign by hand");
}

#[test]
fn a_rejected_pair_no_longer_competes() {
    let mut bench = Bench::connected();
    let invoice = bench.issue("8500.00", issued_on());
    let twin = bench.copy_invoice(invoice.id, "D20260001", "");
    bench.sync(&[paid(1).vs(&vs(&invoice)), paid(2).vs(&vs(&invoice))]);
    let (first, second) = (bench.movement(1), bench.movement(2));
    for (movement, id) in [(first, twin), (second, invoice.id), (second, twin)] {
        bank::reject_match(&mut bench.db, Actor::Gui, movement, id).expect("reject");
    }
    assert_eq!(
        candidates(&mut bench, 1),
        [(invoice.id, MatchKind::Exact, vec![])]
    );
}

#[test]
fn a_dismissed_movement_can_be_brought_back() {
    let mut bench = Bench::connected();
    let invoice = bench.issue("8500.00", issued_on());
    let rows = [
        paid(1).vs(&vs(&invoice)),
        row(2, "2026-12-11", "50.00"),
        row(3, "2026-12-12", "60.00"),
    ];
    bench.sync(&rows);
    let ids = [bench.movement(1), bench.movement(2)];
    bank::set_dismissed(&mut bench.db, Actor::Gui, &ids, true).expect("dismiss");
    let hidden =
        |overview: &BankOverview| -> Vec<i64> { overview.dismissed.iter().map(|m| m.id).collect() };
    let overview = bench.overview();
    assert!(overview.suggestions.is_empty());
    assert_eq!(overview.unmatched.len(), 1);
    assert_eq!(hidden(&overview), [ids[1], ids[0]], "newest first");
    for id in ids {
        assert_eq!(bench.audit("bank_movement", id).len(), 1);
    }
    assert_eq!(
        conflict(bench.confirm(1, invoice.id, MatchKind::Exact)),
        "bank_movement_dismissed"
    );

    // Downloading it again does not bring it back; the user does.
    assert_eq!(bench.sync(&rows).exact, 0);
    assert_eq!(hidden(&bench.overview()), [ids[1], ids[0]]);
    bank::set_dismissed(&mut bench.db, Actor::Gui, &ids, false).expect("bring back");
    assert!(bench.overview().dismissed.is_empty());
    assert_eq!(only_kind(&mut bench, 1), Some(MatchKind::Exact));
}

#[test]
fn a_dismissed_movement_no_longer_competes() {
    let mut bench = Bench::connected();
    let invoice = bench.issue("8500.00", issued_on());
    bench.sync(&[paid(1).vs(&vs(&invoice)), paid(2).vs(&vs(&invoice))]);
    let second = bench.movement(2);
    bank::set_dismissed(&mut bench.db, Actor::Gui, &[second], true).expect("dismiss");
    assert_eq!(only_kind(&mut bench, 1), Some(MatchKind::Exact));
}

#[test]
fn rejecting_or_dismissing_something_unknown_changes_nothing() {
    let mut bench = Bench::connected();
    let invoice = bench.issue("8500.00", issued_on());
    bench.sync(&[paid(1).vs(&vs(&invoice))]);
    let movement = bench.movement(1);
    let entries = bench.count("audit_log");
    for result in [
        bank::set_dismissed(&mut bench.db, Actor::Gui, &[movement, 999], true),
        bank::reject_match(&mut bench.db, Actor::Gui, 999, invoice.id),
        bank::reject_match(&mut bench.db, Actor::Gui, movement, Uuid::nil()),
    ] {
        assert_eq!(conflict(result), "not_found");
    }
    assert_eq!(bench.count("audit_log"), entries);
    assert_eq!(only_kind(&mut bench, 1), Some(MatchKind::Exact));
}

// --- AC-22: only the desktop app decides ----------------------------------------------------------------------------------

#[test]
fn only_the_desktop_app_confirms_rejects_or_dismisses() {
    let mut bench = Bench::connected();
    let invoice = bench.issue("8500.00", issued_on());
    bench.sync(&[paid(1).vs(&vs(&invoice))]);
    let movement = bench.movement(1);
    for actor in [Actor::Cli, Actor::Mcp] {
        let db = &mut bench.db;
        for result in [
            bank::confirm_payment(
                db,
                actor,
                movement,
                invoice.id,
                MatchKind::Exact,
                &[],
                date(2026, 12, 15),
            ),
            bank::reject_match(db, actor, movement, invoice.id),
            bank::set_dismissed(db, actor, &[movement], true),
        ] {
            assert_eq!(conflict(result), "gui_only", "{actor}");
        }
    }
    assert_eq!(only_kind(&mut bench, 1), Some(MatchKind::Exact));
    assert_eq!(bench.invoice(invoice.id).status, InvoiceStatus::Issued);
}

// --- What the screens read ----------------------------------------------------------------------------------------------------

#[test]
fn an_invoice_shows_its_suggestions_until_it_is_paid() {
    let mut bench = Bench::connected();
    let invoice = bench.issue("8500.00", issued_on());
    let other = bench.issue("100.00", issued_on());
    bench.sync(&[paid(1).vs(&vs(&invoice)), row(2, "2026-12-10", "9.00")]);
    let payments = bank::invoice_payments(&mut bench.db, Actor::Gui, invoice.id).expect("payments");
    assert!(payments.linked.is_empty());
    assert_eq!(payments.suggestions.len(), 1);
    assert_eq!(payments.suggestions[0].movement.id, bench.movement(1));
    let none = bank::invoice_payments(&mut bench.db, Actor::Gui, other.id).expect("payments");
    assert!(none.linked.is_empty() && none.suggestions.is_empty());
    let missing = bank::invoice_payments(&mut bench.db, Actor::Gui, Uuid::nil());
    assert_eq!(missing.expect_err("no such invoice").code(), "not_found");
}

#[test]
fn assignable_invoices_are_the_open_and_paid_ones_best_first() {
    let mut bench = Bench::connected();
    let late = bench.issue_due_in("100.00", issued_on(), 30);
    let early = bench.issue_due_in("200.00", issued_on(), 5);
    let paid_by_hand = bench.issue_due_in("300.00", issued_on(), 1);
    service::invoices::mark_paid(
        &mut bench.db,
        Actor::Gui,
        paid_by_hand.id,
        date(2026, 12, 9),
        date(2026, 12, 9),
    )
    .expect("by hand");
    let cancelled = bench.issue("400.00", issued_on());
    bench.set_status(cancelled.id, "cancelled");
    bench.draft("8500.00", issued_on(), 14);
    let exact = bench.issue_due_in("8500.00", issued_on(), 60);
    bench.sync(&[paid(1).vs(&vs(&exact))]);
    let movement = bench.movement(1);
    let listed: Vec<_> = bank::assignable_invoices(&mut bench.db, Actor::Gui, movement)
        .expect("assignable")
        .into_iter()
        .map(|c| (c.invoice_id, c.kind))
        .collect();
    assert_eq!(
        listed,
        [
            (exact.id, MatchKind::Exact),
            (early.id, MatchKind::Manual),
            (late.id, MatchKind::Manual),
            (paid_by_hand.id, MatchKind::Manual),
        ]
    );
    let missing = bank::assignable_invoices(&mut bench.db, Actor::Gui, 999);
    assert_eq!(missing.expect_err("no such movement").code(), "not_found");
}

/// Assigning by hand is mostly for an invoice that waits for money. Old paid
/// ones must not stand before it.
#[test]
fn open_invoices_are_offered_first() {
    let mut bench = Bench::connected();
    let old = bench.issue("100.00", date(2026, 1, 5));
    let newer = bench.issue("200.00", date(2026, 6, 1));
    let late = bench.issue_due_in("300.00", issued_on(), 30);
    let early = bench.issue_due_in("400.00", issued_on(), 5);
    for (invoice, day) in [(&old, date(2026, 1, 20)), (&newer, date(2026, 6, 10))] {
        service::invoices::mark_paid(&mut bench.db, Actor::Gui, invoice.id, day, day)
            .expect("paid");
    }
    bench.sync(&[row(1, "2026-12-10", "5.00")]);
    let movement = bench.movement(1);
    let listed: Vec<Uuid> = bank::assignable_invoices(&mut bench.db, Actor::Gui, movement)
        .expect("assignable")
        .into_iter()
        .map(|candidate| candidate.invoice_id)
        .collect();
    // Open ones by due date, then paid ones from the newest.
    assert_eq!(listed, [early.id, late.id, newer.id, old.id]);
}

/// The invoice stays paid after a reversal, so its detail must say that the
/// money went back.
#[test]
fn a_reversed_payment_is_marked_on_its_invoice() {
    let mut bench = Bench::connected();
    let invoice = bench.issue("8500.00", issued_on());
    let payment = paid(1).vs(&vs(&invoice)).order(500);
    bench.sync(std::slice::from_ref(&payment));
    bench
        .confirm(1, invoice.id, MatchKind::Exact)
        .expect("confirm");
    // As the screen gets it.
    let reversed = |bench: &mut Bench| {
        let payments =
            bank::invoice_payments(&mut bench.db, Actor::Gui, invoice.id).expect("payments");
        let json = serde_json::to_value(payments).expect("json");
        assert_eq!(json["linked"].as_array().map(Vec::len), Some(1));
        json["linked"][0]["reversed"].clone()
    };
    let before = reversed(&mut bench);
    bench.sync(&[payment, row(2, "2026-12-14", "-8500.00").order(500)]);
    let after = reversed(&mut bench);
    assert_eq!((before, after), (false.into(), true.into()));
}

/// The notice about a reversed payment can be closed. The link, the invoice
/// and the mark in its detail stay; a payment that was not reversed cannot be
/// hidden.
#[test]
fn the_notice_about_a_reversed_payment_can_be_closed() {
    let mut bench = Bench::connected();
    let invoice = bench.issue("8500.00", issued_on());
    let payment = paid(1).vs(&vs(&invoice)).order(500);
    bench.sync(std::slice::from_ref(&payment));
    bench
        .confirm(1, invoice.id, MatchKind::Exact)
        .expect("confirm");
    let id = bench.movement(1);
    let refused = bank::set_dismissed(&mut bench.db, Actor::Gui, &[id], true).expect_err("linked");
    assert_eq!(refused.code(), "bank_movement_assigned");

    bench.sync(&[payment, row(2, "2026-12-14", "-8500.00").order(500)]);
    assert_eq!(bench.overview().reversed_payments.len(), 1);
    bank::set_dismissed(&mut bench.db, Actor::Gui, &[id], true).expect("close the notice");
    let overview = bench.overview();
    assert!(overview.reversed_payments.is_empty() && overview.dismissed.is_empty());
    let payments = bank::invoice_payments(&mut bench.db, Actor::Gui, invoice.id).expect("payments");
    assert!(payments.linked.len() == 1 && payments.linked[0].reversed);
}

/// A reversal keeps belonging to the payment it was recognised with. A payment
/// of the same order that arrives later, even one booked earlier, does not
/// take it over, so a closed notice cannot hide the next reversal.
#[test]
fn a_closed_notice_does_not_hide_a_later_reversal() {
    let mut bench = Bench::connected();
    let invoice = bench.issue("8500.00", issued_on());
    let symbol = vs(&invoice);
    let first = row(2, "2026-12-10", "8500.00").vs(&symbol).order(500);
    let back = row(3, "2026-12-11", "-8500.00").order(500);
    bench.sync(std::slice::from_ref(&first));
    bench
        .confirm(2, invoice.id, MatchKind::Exact)
        .expect("confirm");
    bench.sync(&[first.clone(), back.clone()]);
    let id = bench.movement(2);
    bank::set_dismissed(&mut bench.db, Actor::Gui, &[id], true).expect("close the notice");

    let late = row(1, "2026-12-09", "8500.00").vs(&symbol).order(500);
    bench.sync(&[late.clone(), first.clone(), back.clone()]);
    bench
        .confirm(1, invoice.id, MatchKind::AlreadyPaid)
        .expect("the late payment is not the reversed one");
    assert!(bench.overview().reversed_payments.is_empty());

    let back_again = row(4, "2026-12-14", "-8500.00").order(500);
    bench.sync(&[late, first, back, back_again]);
    let notices = bench.overview().reversed_payments;
    assert_eq!(notices.len(), 1, "the second reversal needs its own notice");
    assert_eq!(notices[0].movement.id, bench.movement(1));
}

/// One invoice has one due date on the dashboard. For a customer who counts
/// from delivery that is not the printed one.
#[test]
fn a_suggestion_shows_the_day_the_payment_is_due() {
    let mut bench = Bench::connected();
    let invoice = bench.issue("8500.00", issued_on());
    bench
        .db
        .conn()
        .execute(
            "UPDATE contacts SET due_from_delivery = 1 WHERE id = ?1",
            [bench.customer.id],
        )
        .expect("customer rule");
    let late = bench.issue("900.00", issued_on());
    let delivered = service::invoices::mark_delivered(
        &mut bench.db,
        Actor::Gui,
        late.id,
        date(2026, 12, 8),
        date(2026, 12, 8),
    )
    .expect("delivered");
    assert_ne!(delivered.payment_due(), delivered.due_date);
    bench.sync(&[row(1, "2026-12-10", "900.00").vs(&vs(&late))]);

    let due = |list: &[InvoiceCandidate], id: Uuid| {
        list.iter()
            .find(|candidate| candidate.invoice_id == id)
            .expect("listed")
            .due_date
    };
    let suggested = bench.overview().suggestions.remove(0).candidates;
    assert_eq!(due(&suggested, late.id), delivered.payment_due());
    let movement = bench.movement(1);
    let listed =
        bank::assignable_invoices(&mut bench.db, Actor::Gui, movement).expect("assignable");
    assert_eq!(due(&listed, late.id), delivered.payment_due());
    assert_eq!(due(&listed, invoice.id), invoice.due_date);
}

#[test]
fn unmatched_movements_are_newest_first_and_at_most_200() {
    let mut bench = Bench::connected();
    let rows: Vec<Row> = (1..=201)
        .map(|id| {
            // Day 1 for the first movement, day 2 for the rest.
            let day = if id == 1 { "2026-12-01" } else { "2026-12-02" };
            row(id, day, "1.00")
        })
        .collect();
    assert_eq!(bench.sync(&rows).inserted, 201);
    let unmatched = bench.overview().unmatched;
    assert_eq!(unmatched.len(), 200);
    let oldest = bench.movement(1);
    assert!(unmatched.iter().all(|u| u.movement.id != oldest));
}

/// A database that never saw a bank answers calmly.
#[test]
fn the_overview_of_an_unconnected_database_is_empty() {
    let mut bench = Bench::unconnected();
    let overview = bench.overview();
    assert!(!overview.connected);
    assert!(overview.suggestions.is_empty() && overview.unmatched.is_empty());
    assert!(overview.dismissed.is_empty() && overview.reversed_payments.is_empty());
}

/// Every issued invoice asks for its bank payments, also where no account
/// was ever connected.
#[test]
fn an_invoice_without_a_connected_account_has_no_bank_payments() {
    let mut bench = Bench::unconnected();
    let invoice = bench.issue("8500.00", issued_on());
    let payments = bank::invoice_payments(&mut bench.db, Actor::Gui, invoice.id).expect("payments");
    assert!(payments.linked.is_empty() && payments.suggestions.is_empty());
}

/// The bank path follows the same rule as marking paid by hand: nothing is
/// linked and the invoice stays open.
#[test]
fn a_booking_day_in_the_future_is_refused() {
    let mut bench = Bench::connected();
    let invoice = bench.issue("8500.00", issued_on());
    bench.sync(&[paid(1).vs(&vs(&invoice))]);
    let movement = bench.movement(1);
    let mut confirm = |today| {
        bank::confirm_payment(
            &mut bench.db,
            Actor::Gui,
            movement,
            invoice.id,
            MatchKind::Exact,
            &[],
            today,
        )
    };
    let err = confirm(date(2026, 12, 9)).expect_err("booked on 10 December");
    assert_eq!(err.issues(), [Issue::new(IssueCode::DateOrder, "paid_on")]);
    confirm(date(2026, 12, 10)).expect("on the booking day");
    assert_eq!(bench.count("bank_payment_links"), 1);
    assert_eq!(bench.invoice(invoice.id).paid_at, Some(date(2026, 12, 10)));
}
