//! How much of an invoice has been paid, and on which day each part counts
//! as income.
//!
//! Income is the money that arrived, on the day it arrived (cash basis, as in
//! the flat-tax tracker of [`crate::service::overview`]). Splatno's own
//! conventions, without a source:
//!
//! - a payment from the bank counts with its real amount on the booking day;
//! - what an invoice marked paid by hand has beyond its bank payments counts
//!   on the day the user entered;
//! - a payment the bank took back does not count at all, not even on the day
//!   it first arrived.
//!
//! Everything is derived on read. The status cannot follow a reversal, because
//! it only moves forward, and links to bank movements never change.

use std::collections::HashMap;

use chrono::NaiveDate;
use uuid::Uuid;

use crate::domain::bank_movement::BankMovement;
use crate::domain::invoice::{Invoice, InvoiceKind, InvoiceStatus};
use crate::domain::payment_match::reversed_movements;
use crate::money::{Amount, Currency};

/// What the rules need to know about an invoice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Billed {
    pub kind: InvoiceKind,
    pub status: InvoiceStatus,
    pub total: Amount,
    pub currency: Currency,
    pub paid_at: Option<NaiveDate>,
}

impl From<&Invoice> for Billed {
    fn from(invoice: &Invoice) -> Self {
        Billed {
            kind: invoice.kind,
            status: invoice.status,
            total: invoice.totals.total,
            currency: invoice.currency,
            paid_at: invoice.paid_at,
        }
    }
}

/// A bank movement linked to the invoice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BankPayment {
    pub amount: Amount,
    /// As the bank wrote it; not always one Splatno invoices in.
    pub currency: String,
    pub booked_on: NaiveDate,
    /// The bank took it back later.
    pub reversed: bool,
}

/// The bank movements linked to each invoice.
#[derive(Debug, Clone, Default)]
pub struct BankPayments(HashMap<Uuid, Vec<BankPayment>>);

impl BankPayments {
    /// `movements` must be every stored one: a reversal is recognised only
    /// next to the payment it took back. `paid_by` says which invoice a
    /// movement is linked to.
    pub fn new(movements: &[BankMovement], paid_by: &HashMap<i64, Uuid>) -> Self {
        let reversed = reversed_movements(movements);
        let mut by_invoice: HashMap<Uuid, Vec<BankPayment>> = HashMap::new();
        for movement in movements {
            if let Some(invoice) = paid_by.get(&movement.id) {
                by_invoice.entry(*invoice).or_default().push(BankPayment {
                    amount: movement.data.amount,
                    currency: movement.data.currency.clone(),
                    booked_on: movement.data.booked_on,
                    reversed: reversed.contains(&movement.id),
                });
            }
        }
        BankPayments(by_invoice)
    }

    /// What was received on the invoice `id`.
    pub fn received(&self, id: Uuid, invoice: Billed) -> Received {
        Received::of(invoice, self.0.get(&id).map_or(&[], Vec::as_slice))
    }
}

/// Money received on one day.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IncomeEvent {
    pub on: NaiveDate,
    pub amount: Amount,
}

/// What was received on an invoice and what is still owed.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Received {
    pub events: Vec<IncomeEvent>,
    /// The part of the total not received, never negative.
    pub outstanding: Amount,
    /// The part of the total no valid bank payment covers. Larger than
    /// `outstanding` where the user marked the invoice paid by hand: that
    /// money may still turn up among the bank's movements.
    pub expected_from_bank: Amount,
    /// The latest booking day of a valid bank payment.
    pub last_bank_payment_on: Option<NaiveDate>,
    /// The bank took a linked payment back and money is owed.
    pub payment_reversed: bool,
}

impl Received {
    /// Applies the rules to one invoice and the movements linked to it.
    /// Drafts, cancelled invoices and credit notes bring and owe nothing.
    pub fn of(invoice: Billed, payments: &[BankPayment]) -> Received {
        let counts = invoice.kind == InvoiceKind::Invoice
            && matches!(
                invoice.status,
                InvoiceStatus::Issued | InvoiceStatus::PartiallyPaid | InvoiceStatus::Paid
            );
        if !counts {
            return Received::default();
        }
        // Confirming refuses another currency; money that cannot be added up
        // must not count wrongly if it is there all the same.
        let payments = || {
            payments
                .iter()
                .filter(|payment| payment.currency == invoice.currency.as_str())
        };
        let mut events: Vec<IncomeEvent> = payments()
            .filter(|payment| !payment.reversed)
            .map(|payment| IncomeEvent {
                on: payment.booked_on,
                amount: payment.amount,
            })
            .collect();
        let from_bank: Amount = events.iter().map(|event| event.amount).sum();
        let last_bank_payment_on = events.iter().map(|event| event.on).max();
        // With the reversed ones: money that came through the bank and went
        // back was never paid in another way, although the status stays paid.
        let linked: Amount = payments().map(|payment| payment.amount).sum();
        let by_hand = rest(invoice.total, linked);
        if invoice.status == InvoiceStatus::Paid
            && by_hand > Amount::ZERO
            && let Some(on) = invoice.paid_at
        {
            events.push(IncomeEvent {
                on,
                amount: by_hand,
            });
        }
        let received: Amount = events.iter().map(|event| event.amount).sum();
        let outstanding = rest(invoice.total, received);
        Received {
            events,
            outstanding,
            expected_from_bank: rest(invoice.total, from_bank),
            last_bank_payment_on,
            payment_reversed: outstanding > Amount::ZERO
                && payments().any(|payment| payment.reversed),
        }
    }

    /// Everything received so far.
    pub fn total(&self) -> Amount {
        self.events.iter().map(|event| event.amount).sum()
    }

    /// What was received on the days `from..=to`.
    pub fn between(&self, from: NaiveDate, to: NaiveDate) -> Amount {
        self.events
            .iter()
            .filter(|event| (from..=to).contains(&event.on))
            .map(|event| event.amount)
            .sum()
    }
}

/// `total - paid`, or zero when more was paid.
fn rest(total: Amount, paid: Amount) -> Amount {
    (total - paid).max(Amount::ZERO)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 11, d).expect("valid date")
    }

    fn czk(crowns: i64) -> Amount {
        Amount::from_minor(crowns * 100)
    }

    fn billed(status: InvoiceStatus, paid_at: Option<NaiveDate>) -> Billed {
        Billed {
            kind: InvoiceKind::Invoice,
            status,
            total: czk(100),
            currency: Currency::Czk,
            paid_at,
        }
    }

    fn payment(crowns: i64, on: NaiveDate) -> BankPayment {
        BankPayment {
            amount: czk(crowns),
            currency: "CZK".into(),
            booked_on: on,
            reversed: false,
        }
    }

    #[test]
    fn the_part_marked_by_hand_is_what_the_bank_did_not_bring() {
        let paid = billed(InvoiceStatus::Paid, Some(day(20)));
        let received = Received::of(paid, &[payment(60, day(5))]);
        assert_eq!(received.between(day(5), day(5)), czk(60));
        assert_eq!(received.between(day(20), day(20)), czk(40));
        assert_eq!(received.total(), czk(100));
        assert_eq!(received.outstanding, Amount::ZERO);
        assert_eq!(received.expected_from_bank, czk(40));
    }

    #[test]
    fn a_reversed_payment_is_not_replaced_by_money_paid_by_hand() {
        let reversed = BankPayment {
            reversed: true,
            ..payment(100, day(5))
        };
        let received = Received::of(billed(InvoiceStatus::Paid, Some(day(5))), &[reversed]);
        assert!(received.events.is_empty());
        assert_eq!(received.outstanding, czk(100));
        assert!(received.payment_reversed);
    }

    #[test]
    fn drafts_cancelled_invoices_and_credit_notes_do_not_count() {
        let credit_note = Billed {
            kind: InvoiceKind::CreditNote,
            ..billed(InvoiceStatus::Paid, Some(day(5)))
        };
        for invoice in [
            billed(InvoiceStatus::Draft, None),
            billed(InvoiceStatus::Cancelled, Some(day(5))),
            credit_note,
        ] {
            let received = Received::of(invoice, &[payment(60, day(5))]);
            assert_eq!(received, Received::default(), "{invoice:?}");
        }
    }

    #[test]
    fn money_in_another_currency_does_not_count() {
        let euro = BankPayment {
            currency: "EUR".into(),
            ..payment(100, day(5))
        };
        let received = Received::of(billed(InvoiceStatus::PartiallyPaid, None), &[euro]);
        assert_eq!(received.total(), Amount::ZERO);
        assert_eq!(received.outstanding, czk(100));
    }
}
