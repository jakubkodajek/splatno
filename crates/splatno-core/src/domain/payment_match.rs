//! Which invoice an incoming payment belongs to.
//!
//! The rules only compare exact values: variable symbol, amount, currency
//! and dates. They are a convention of Splatno (no law or standard says how
//! to match payments), and the user confirms every result, because "paid"
//! cannot be taken back. Suggestions are computed on every read and never
//! stored, so they cannot go stale.

use std::collections::{HashMap, HashSet};

use chrono::NaiveDate;
use uuid::Uuid;

use crate::domain::bank_movement::BankMovement;
use crate::domain::invoice::{InvoiceKind, InvoiceStatus};
use crate::money::{Amount, Currency};

text_enum! {
    /// How well a movement fits an invoice, best first.
    pub enum MatchKind {
        /// Variable symbol, amount and currency agree and nothing competes.
        Exact => "exact",
        /// They agree, but not unambiguously; see [`CheckReason`].
        Check => "check",
        /// Only the variable symbol agrees.
        VsOnly => "vs_only",
        /// No usable variable symbol; only amount and currency agree.
        AmountOnly => "amount_only",
        /// Fits what an invoice that is paid already still misses from the
        /// bank: it was marked paid by hand, or the bank took its payment
        /// back. Confirming only links the two.
        AlreadyPaid => "already_paid",
        /// No rule suggests the pair; the user chose it.
        Manual => "manual",
    }
}

text_enum! {
    /// Why a full agreement is [`MatchKind::Check`] and not
    /// [`MatchKind::Exact`].
    pub enum CheckReason {
        /// Several open invoices fit the movement.
        SeveralInvoices => "several_invoices",
        /// Several movements fit the invoice.
        SeveralMovements => "several_movements",
        /// The money came before the invoice was issued.
        BeforeIssue => "before_issue",
    }
}

/// Most invoices suggested by amount alone.
const MAX_AMOUNT_ONLY: usize = 5;

/// A non-draft invoice as the rules see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchInvoice {
    pub id: Uuid,
    pub kind: InvoiceKind,
    pub number: String,
    pub customer_name: String,
    pub status: InvoiceStatus,
    pub variable_symbol: Option<String>,
    pub total: Amount,
    /// The part of `total` no bank payment covers yet
    /// ([`crate::domain::received::Received::expected_from_bank`]). A payment
    /// that fits has this amount: after a part payment that is the rest.
    pub expected: Amount,
    /// What is still owed. Unlike `expected`, zero once the invoice was marked
    /// paid by hand.
    pub outstanding: Amount,
    /// The latest booking day of its valid bank payments.
    pub last_payment_on: Option<NaiveDate>,
    pub currency: Currency,
    pub issue_date: Option<NaiveDate>,
    /// The day the payment is expected
    /// ([`crate::domain::invoice::Invoice::payment_due`]), not always the
    /// printed one.
    pub due_date: Option<NaiveDate>,
}

impl MatchInvoice {
    /// Waiting for money.
    pub fn is_open(&self) -> bool {
        self.kind == InvoiceKind::Invoice
            && matches!(
                self.status,
                InvoiceStatus::Issued | InvoiceStatus::PartiallyPaid
            )
    }

    /// Paid, no matter how.
    pub fn is_paid(&self) -> bool {
        self.kind == InvoiceKind::Invoice && self.status == InvoiceStatus::Paid
    }

    fn agrees_on_money(&self, movement: &BankMovement) -> bool {
        self.expected == movement.data.amount && self.currency.as_str() == movement.data.currency
    }
}

/// One suggested pair.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate<'a> {
    pub invoice: &'a MatchInvoice,
    pub kind: MatchKind,
    /// Filled for [`MatchKind::Check`] only.
    pub reasons: Vec<CheckReason>,
}

/// A variable symbol in comparable form: digits without leading zeros, or
/// `None` if there is nothing to compare (empty, only zeros, not a number).
/// Banks pad symbols with zeros, so `0020260001` is `20260001`.
pub fn comparable_symbol(raw: Option<&str>) -> Option<&str> {
    let symbol = raw?.trim();
    if !symbol.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let digits = symbol.trim_start_matches('0');
    (!digits.is_empty()).then_some(digits)
}

/// The movements that a reversal took back, and the reversals themselves.
///
/// A reversal (storno) has its own ID, the same payment order and the
/// opposite amount (Fio API v1.9). Movements of one account, order and
/// currency with opposite amounts are paired one to one, in the order they
/// were stored: a movement that arrives later, whatever its booking day, never
/// changes an earlier pair, on which the user may have acted. A transfer and
/// its fee share the order too, but their amounts are not opposite.
pub(crate) fn reversed_movements(movements: &[BankMovement]) -> HashSet<i64> {
    type Key<'a> = (i64, &'a str, &'a str, u64);
    let mut groups: HashMap<Key<'_>, (Vec<&BankMovement>, Vec<&BankMovement>)> = HashMap::new();
    for movement in movements {
        let data = &movement.data;
        let Some(order) = data.order_ref.as_deref() else {
            continue;
        };
        let key = (
            movement.bank_account_id,
            order,
            data.currency.as_str(),
            data.amount.minor().unsigned_abs(),
        );
        let (incoming, outgoing) = groups.entry(key).or_default();
        match data.amount.minor() {
            1.. => incoming.push(movement),
            0 => {}
            _ => outgoing.push(movement),
        }
    }
    let mut reversed = HashSet::new();
    for (mut incoming, mut outgoing) in groups.into_values() {
        incoming.sort_by_key(|m| m.id);
        outgoing.sort_by_key(|m| m.id);
        for (one, other) in incoming.iter().zip(&outgoing) {
            reversed.extend([one.id, other.id]);
        }
    }
    reversed
}

/// The matching rules over one consistent set of data: every stored
/// movement, every non-draft invoice, the linked movements and the rejected
/// pairs.
#[derive(Debug)]
pub struct Matcher<'a> {
    invoices: &'a [MatchInvoice],
    linked: &'a HashSet<i64>,
    rejected: &'a HashSet<(i64, Uuid)>,
    reversed: HashSet<i64>,
    /// Candidate movements by symbol, amount and currency.
    competing: HashMap<(&'a str, Amount, &'a str), Vec<i64>>,
    by_symbol: HashMap<&'a str, Vec<&'a MatchInvoice>>,
}

impl<'a> Matcher<'a> {
    pub fn new(
        movements: &'a [BankMovement],
        invoices: &'a [MatchInvoice],
        linked: &'a HashSet<i64>,
        rejected: &'a HashSet<(i64, Uuid)>,
    ) -> Self {
        let mut by_symbol: HashMap<&str, Vec<&MatchInvoice>> = HashMap::new();
        for invoice in invoices {
            if let Some(symbol) = comparable_symbol(invoice.variable_symbol.as_deref()) {
                by_symbol.entry(symbol).or_default().push(invoice);
            }
        }
        let mut matcher = Matcher {
            invoices,
            linked,
            rejected,
            reversed: reversed_movements(movements),
            competing: HashMap::new(),
            by_symbol,
        };
        for movement in movements {
            if !matcher.is_candidate(movement) {
                continue;
            }
            if let Some(symbol) = comparable_symbol(movement.data.variable_symbol.as_deref()) {
                let key = (
                    symbol,
                    movement.data.amount,
                    movement.data.currency.as_str(),
                );
                matcher.competing.entry(key).or_default().push(movement.id);
            }
        }
        matcher
    }

    /// Whether the bank took the movement back (or it is the taking back).
    pub fn is_reversed(&self, movement_id: i64) -> bool {
        self.reversed.contains(&movement_id)
    }

    /// Whether the movement is an incoming payment still to be decided.
    pub fn is_candidate(&self, movement: &BankMovement) -> bool {
        movement.data.amount > Amount::ZERO
            && !movement.dismissed
            && !self.linked.contains(&movement.id)
            && !self.is_reversed(movement.id)
    }

    /// The invoice the movement's variable symbol belongs to, whatever its
    /// status. A hint for movements without a suggestion.
    pub fn symbol_owner(&self, movement: &BankMovement) -> Option<&'a MatchInvoice> {
        self.with_symbol_of(movement).first().copied()
    }

    /// The suggested invoices for a movement, best first. The first rule that
    /// finds something wins; rejected pairs do not count in any of them.
    pub fn candidates(&self, movement: &BankMovement) -> Vec<Candidate<'a>> {
        if !self.is_candidate(movement) {
            return Vec::new();
        }
        let same_symbol = self.with_symbol_of(movement);
        let pick = |fits: &dyn Fn(&MatchInvoice) -> bool| -> Vec<&'a MatchInvoice> {
            let mut found: Vec<_> = same_symbol
                .iter()
                .copied()
                .filter(|i| self.may_pair(movement, i) && fits(i))
                .collect();
            sort_by_due_date(&mut found);
            found
        };

        // 1. Symbol, amount and currency agree with an open invoice.
        let full = pick(&|i| i.is_open() && i.agrees_on_money(movement));
        if !full.is_empty() {
            let several_invoices = full.len() > 1;
            return full
                .into_iter()
                .map(|invoice| self.full_agreement(movement, invoice, several_invoices))
                .collect();
        }
        // 2. The same, but the invoice is paid already. One the bank paid in
        // full expects nothing more, so it never agrees.
        let paid = pick(&|i| i.is_paid() && i.agrees_on_money(movement));
        if !paid.is_empty() {
            return suggest(paid, MatchKind::AlreadyPaid);
        }
        // 3. Only the symbol agrees.
        let symbol_only = pick(&MatchInvoice::is_open);
        if !symbol_only.is_empty() {
            return suggest(symbol_only, MatchKind::VsOnly);
        }
        // 4. Only the amount, and only if the symbol names no invoice: a
        // symbol that does name one outweighs a guess by amount.
        if !same_symbol.is_empty() {
            return Vec::new();
        }
        let mut same_amount: Vec<_> = self
            .invoices
            .iter()
            .filter(|i| {
                i.is_open()
                    && i.agrees_on_money(movement)
                    && i.issue_date.is_some_and(|d| d <= movement.data.booked_on)
                    && self.may_pair(movement, i)
            })
            .collect();
        sort_by_due_date(&mut same_amount);
        same_amount.truncate(MAX_AMOUNT_ONLY);
        suggest(same_amount, MatchKind::AmountOnly)
    }

    fn with_symbol_of(&self, movement: &BankMovement) -> &[&'a MatchInvoice] {
        comparable_symbol(movement.data.variable_symbol.as_deref())
            .and_then(|symbol| self.by_symbol.get(symbol))
            .map_or(&[], Vec::as_slice)
    }

    /// An invoice over nothing cannot be paid, and a rejected pair stays
    /// rejected.
    fn may_pair(&self, movement: &BankMovement, invoice: &MatchInvoice) -> bool {
        invoice.total > Amount::ZERO && !self.rejected.contains(&(movement.id, invoice.id))
    }

    fn full_agreement(
        &self,
        movement: &BankMovement,
        invoice: &'a MatchInvoice,
        several_invoices: bool,
    ) -> Candidate<'a> {
        let mut reasons = Vec::new();
        if several_invoices {
            reasons.push(CheckReason::SeveralInvoices);
        }
        let several_movements = comparable_symbol(movement.data.variable_symbol.as_deref())
            .and_then(|symbol| {
                self.competing.get(&(
                    symbol,
                    movement.data.amount,
                    movement.data.currency.as_str(),
                ))
            })
            .is_some_and(|ids| {
                ids.iter()
                    .any(|id| *id != movement.id && !self.rejected.contains(&(*id, invoice.id)))
            });
        if several_movements {
            reasons.push(CheckReason::SeveralMovements);
        }
        if invoice
            .issue_date
            .is_none_or(|issued| movement.data.booked_on < issued)
        {
            reasons.push(CheckReason::BeforeIssue);
        }
        let kind = if reasons.is_empty() {
            MatchKind::Exact
        } else {
            MatchKind::Check
        };
        Candidate {
            invoice,
            kind,
            reasons,
        }
    }
}

fn suggest(invoices: Vec<&MatchInvoice>, kind: MatchKind) -> Vec<Candidate<'_>> {
    invoices
        .into_iter()
        .map(|invoice| Candidate {
            invoice,
            kind,
            reasons: Vec::new(),
        })
        .collect()
}

/// Oldest due first; the number makes the order stable.
fn sort_by_due_date(invoices: &mut [&MatchInvoice]) {
    invoices.sort_by(|a, b| (a.due_date, &a.number).cmp(&(b.due_date, &b.number)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symbols_compare_without_leading_zeros() {
        for (raw, expected) in [
            (Some("0020260001"), Some("20260001")),
            (Some(" 20260001 "), Some("20260001")),
            (Some("10"), Some("10")),
            (Some("0000"), None),
            (Some(""), None),
            (Some("20260001A"), None),
            (Some("-1"), None),
            // Arabic-Indic digits are not a symbol.
            (Some("\u{0661}"), None),
            (None, None),
        ] {
            assert_eq!(comparable_symbol(raw), expected, "{raw:?}");
        }
    }
}
