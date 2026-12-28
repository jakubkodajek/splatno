//! Which invoice a payment belongs to: suggestions, and the user's decision.
//!
//! The rules are in [`crate::domain::payment_match`]. Suggestions are computed
//! on every read; confirming computes them again inside its transaction and
//! refuses if the user saw something else.

use std::collections::BTreeSet;

use chrono::NaiveDate;
use rusqlite::Connection;
use serde_json::json;
use uuid::Uuid;

use super::download::count;
use super::{
    BankOverview, InvoiceCandidate, InvoiceHint, InvoicePayments, LinkedPayment, MovementView,
    PaymentSuggestion, ReversedPayment, SeenMatch, UnmatchedMovement,
};
use crate::db::bank::MatchData;
use crate::db::{self, Database};
use crate::domain::actor::Actor;
use crate::domain::bank_movement::{BankMovement, BankProvider};
use crate::domain::payment_match::{Candidate, MatchInvoice, MatchKind, Matcher};
use crate::error::{Error, Result};
use crate::money::Amount;
use crate::service::{invoices, require_gui, require_not_mcp};

/// Most rows in the unmatched and in the dismissed list.
const MAX_LISTED: usize = 200;

/// Suggestions, unmatched and dismissed movements of all accounts.
pub fn overview(db: &mut Database, actor: Actor) -> Result<BankOverview> {
    require_not_mcp(actor, "bank_overview")?;
    let (connections, data) =
        db.read(|tx| Ok((db::bank::connections(tx)?, db::bank::match_data(tx)?)))?;
    let matcher = matcher(&data);
    let mut overview = BankOverview {
        connected: connections.iter().any(|c| c.provider == BankProvider::Fio),
        suggestions: Vec::new(),
        unmatched: Vec::new(),
        dismissed: Vec::new(),
        reversed_payments: Vec::new(),
    };
    for movement in &data.movements {
        let reversed = matcher.is_reversed(movement.id);
        if let Some(invoice_id) = data.paid_by.get(&movement.id) {
            // Dismissed here means that the user has seen the notice.
            if reversed
                && !movement.dismissed
                && let Some(invoice) = find_invoice(&data, *invoice_id)
            {
                overview.reversed_payments.push(ReversedPayment {
                    invoice_id: invoice.id,
                    number: invoice.number.clone(),
                    movement: view(movement),
                });
            }
        } else if movement.data.amount <= Amount::ZERO {
            // Outgoing; only needed to recognise reversals.
        } else if movement.dismissed {
            if overview.dismissed.len() < MAX_LISTED {
                overview.dismissed.push(view(movement));
            }
        } else {
            let candidates = matcher.candidates(movement);
            if !candidates.is_empty() {
                overview.suggestions.push(suggestion(movement, candidates));
            } else if overview.unmatched.len() < MAX_LISTED {
                overview.unmatched.push(UnmatchedMovement {
                    movement: view(movement),
                    reversed,
                    vs_invoice: matcher.symbol_owner(movement).map(|invoice| InvoiceHint {
                        number: invoice.number.clone(),
                        status: invoice.status,
                    }),
                });
            }
        }
    }
    Ok(overview)
}

/// The linked payments of an invoice and the suggestions for it. Each
/// suggestion lists this invoice only; its reasons say if others compete.
pub fn invoice_payments(
    db: &mut Database,
    actor: Actor,
    invoice_id: Uuid,
) -> Result<InvoicePayments> {
    require_not_mcp(actor, "invoice_bank_payments")?;
    let data = db.read(|tx| {
        load_invoice(tx, invoice_id)?;
        db::bank::match_data(tx)
    })?;
    let matcher = matcher(&data);
    let mut payments = InvoicePayments {
        linked: Vec::new(),
        suggestions: Vec::new(),
    };
    for movement in &data.movements {
        if data.paid_by.get(&movement.id) == Some(&invoice_id) {
            payments.linked.push(LinkedPayment {
                movement: view(movement),
                reversed: matcher.is_reversed(movement.id),
            });
        }
        let mut candidates = matcher.candidates(movement);
        candidates.retain(|candidate| candidate.invoice.id == invoice_id);
        if !candidates.is_empty() {
            payments.suggestions.push(suggestion(movement, candidates));
        }
    }
    Ok(payments)
}

/// Every open or paid invoice, for assigning a movement by hand; best match
/// first, then open ones by due date, then paid ones from the newest.
pub fn assignable_invoices(
    db: &mut Database,
    actor: Actor,
    movement_id: i64,
) -> Result<Vec<InvoiceCandidate>> {
    require_not_mcp(actor, "assignable_invoices")?;
    let data = db.read(|tx| db::bank::match_data(tx))?;
    let matcher = matcher(&data);
    let movement = find_movement(&data, movement_id)?;
    let suggested = matcher.candidates(movement);
    let mut listed: Vec<Candidate<'_>> = data
        .invoices
        .iter()
        .filter(|invoice| invoice.is_open() || invoice.is_paid())
        .map(|invoice| {
            suggested
                .iter()
                .find(|candidate| candidate.invoice.id == invoice.id)
                .cloned()
                .unwrap_or(Candidate {
                    invoice,
                    kind: MatchKind::Manual,
                    reasons: Vec::new(),
                })
        })
        .collect();
    listed.sort_by(|a, b| {
        let (left, right) = (a.invoice, b.invoice);
        // `MatchKind` is declared best first; `false` sorts before `true`.
        (a.kind as u8, left.is_paid())
            .cmp(&(b.kind as u8, right.is_paid()))
            .then_with(|| {
                if left.is_paid() {
                    (right.issue_date, &right.number).cmp(&(left.issue_date, &left.number))
                } else {
                    (left.due_date, &left.number).cmp(&(right.due_date, &right.number))
                }
            })
    });
    Ok(listed.into_iter().map(candidate_view).collect())
}

/// Links a movement to an invoice. An open invoice becomes paid if the movement
/// covers what is still owed, otherwise partially paid. It is paid on the
/// latest booking day of its valid payments, whatever order they were
/// confirmed in. Money in another currency than the invoice's is refused,
/// because the two cannot be added up. `seen` is the match as the user saw it;
/// if it changed since, nothing happens (`bank_match_changed`). A day after
/// `today` is refused for an open invoice, as in [`invoices::mark_paid`]. A
/// confirmed payment cannot be taken back.
pub fn confirm_payment(
    db: &mut Database,
    actor: Actor,
    movement_id: i64,
    invoice_id: Uuid,
    seen: &SeenMatch,
    today: NaiveDate,
) -> Result<()> {
    require_gui(actor, "confirm_bank_payment")?;
    db.write(|tx| {
        let data = db::bank::match_data(tx)?;
        let matcher = matcher(&data);
        let movement = find_movement(&data, movement_id)?;
        if movement.data.amount <= Amount::ZERO {
            return Err(Error::Conflict("bank_movement_not_incoming"));
        }
        if data.linked.contains(&movement_id) {
            return Err(Error::Conflict("bank_movement_assigned"));
        }
        if matcher.is_reversed(movement_id) {
            return Err(Error::Conflict("bank_movement_reversed"));
        }
        if movement.dismissed {
            return Err(Error::Conflict("bank_movement_dismissed"));
        }
        load_invoice(tx, invoice_id)?;
        // Drafts are not in `data`; cancelled invoices and credit notes are
        // neither open nor paid.
        let invoice = find_invoice(&data, invoice_id)
            .filter(|invoice| invoice.is_open() || invoice.is_paid())
            .ok_or(Error::Conflict("invoice_not_payable"))?;
        if movement.data.currency != invoice.currency.as_str() {
            return Err(Error::Conflict("bank_movement_other_currency"));
        }
        let (kind, reasons) = matcher
            .candidates(movement)
            .into_iter()
            .find(|candidate| candidate.invoice.id == invoice_id)
            .map_or((MatchKind::Manual, Vec::new()), |candidate| {
                (candidate.kind, candidate.reasons)
            });
        let now = SeenMatch {
            kind,
            reasons,
            status: invoice.status,
            expected: invoice.expected,
            last_payment_on: invoice.last_payment_on,
        };
        if now != *seen {
            return Err(Error::Conflict("bank_match_changed"));
        }

        db::bank::insert_link(tx, movement_id, invoice_id, kind, actor)?;
        let booked_on = movement.data.booked_on;
        if invoice.is_open() && movement.data.amount >= invoice.expected {
            let paid_on = invoice
                .last_payment_on
                .map_or(booked_on, |last| last.max(booked_on));
            invoices::mark_paid_in(
                tx,
                actor,
                invoice_id,
                paid_on,
                today,
                &json!({ "paid_on": paid_on, "source": "bank", "movement_id": movement_id }),
            )?;
        } else if invoice.is_open() {
            invoices::mark_partially_paid_in(
                tx,
                actor,
                invoice_id,
                booked_on,
                today,
                &json!({ "received_on": booked_on, "source": "bank", "movement_id": movement_id }),
            )?;
        }
        audit(
            tx,
            actor,
            movement_id,
            "assign",
            &json!({ "invoice_id": invoice_id, "kind": kind }),
        )
    })
}

/// Stops suggesting this invoice for this movement.
pub fn reject_match(
    db: &mut Database,
    actor: Actor,
    movement_id: i64,
    invoice_id: Uuid,
) -> Result<()> {
    require_gui(actor, "reject_bank_match")?;
    db.write(|tx| {
        let data = db::bank::match_data(tx)?;
        find_movement(&data, movement_id)?;
        if data.linked.contains(&movement_id) {
            return Err(Error::Conflict("bank_movement_assigned"));
        }
        // A draft is never suggested, and a row pointing to it would stop
        // the user from deleting it.
        if load_invoice(tx, invoice_id)?.is_draft() {
            return Err(Error::Conflict("invoice_not_payable"));
        }
        if !db::bank::insert_rejection(tx, movement_id, invoice_id)? {
            return Ok(());
        }
        audit(
            tx,
            actor,
            movement_id,
            "reject_match",
            &json!({ "invoice_id": invoice_id }),
        )
    })
}

/// Marks movements as "not an invoice payment", or brings them back. All or
/// none: an unknown one changes nothing. A confirmed payment can be dismissed
/// only once the bank has reversed it; that closes the notice in the overview
/// and changes neither the link nor the invoice.
pub fn set_dismissed(
    db: &mut Database,
    actor: Actor,
    movement_ids: &[i64],
    dismissed: bool,
) -> Result<()> {
    require_gui(actor, "set_bank_movements_dismissed")?;
    let ids: BTreeSet<i64> = movement_ids.iter().copied().collect();
    db.write(|tx| {
        let data = db::bank::match_data(tx)?;
        let matcher = matcher(&data);
        let now = db::sql_now();
        for id in ids {
            let movement = find_movement(&data, id)?;
            if movement.data.amount <= Amount::ZERO {
                return Err(Error::Conflict("bank_movement_not_incoming"));
            }
            if data.linked.contains(&id) && !matcher.is_reversed(id) {
                return Err(Error::Conflict("bank_movement_assigned"));
            }
            if movement.dismissed == dismissed {
                continue;
            }
            db::bank::set_dismissed(tx, id, dismissed.then_some(now))?;
            let action = if dismissed { "dismiss" } else { "restore" };
            audit(tx, actor, id, action, &json!({}))?;
        }
        Ok(())
    })
}

/// How many movements of an account have a suggestion that one click
/// confirms, and how many have only weaker ones.
pub(super) fn count_suggestions(conn: &Connection, account_id: i64) -> Result<(u32, u32)> {
    let data = db::bank::match_data(conn)?;
    let matcher = matcher(&data);
    let (one_click, weaker): (Vec<MatchKind>, Vec<MatchKind>) = data
        .movements
        .iter()
        .filter(|movement| movement.bank_account_id == account_id)
        .filter_map(|movement| matcher.candidates(movement).first().map(|c| c.kind))
        .partition(|kind| matches!(kind, MatchKind::Exact | MatchKind::AlreadyPaid));
    Ok((count(one_click.len()), count(weaker.len())))
}

// --- Helpers -----------------------------------------------------------------------

fn matcher(data: &MatchData) -> Matcher<'_> {
    Matcher::new(
        &data.movements,
        &data.invoices,
        &data.linked,
        &data.rejected,
    )
}

fn find_movement(data: &MatchData, id: i64) -> Result<&BankMovement> {
    data.movements
        .iter()
        .find(|movement| movement.id == id)
        .ok_or_else(|| Error::not_found("bank_movement", id))
}

fn find_invoice(data: &MatchData, id: Uuid) -> Option<&MatchInvoice> {
    data.invoices.iter().find(|invoice| invoice.id == id)
}

fn load_invoice(conn: &Connection, id: Uuid) -> Result<crate::domain::invoice::Invoice> {
    db::invoices::get(conn, id)?.ok_or_else(|| Error::not_found("invoice", id))
}

fn suggestion(movement: &BankMovement, candidates: Vec<Candidate<'_>>) -> PaymentSuggestion {
    PaymentSuggestion {
        movement: view(movement),
        candidates: candidates.into_iter().map(candidate_view).collect(),
    }
}

fn candidate_view(candidate: Candidate<'_>) -> InvoiceCandidate {
    let invoice = candidate.invoice;
    InvoiceCandidate {
        invoice_id: invoice.id,
        number: invoice.number.clone(),
        customer_name: invoice.customer_name.clone(),
        total: invoice.total,
        expected: invoice.expected,
        outstanding: invoice.outstanding,
        last_payment_on: invoice.last_payment_on,
        currency: invoice.currency,
        status: invoice.status,
        due_date: invoice.due_date,
        kind: candidate.kind,
        reasons: candidate.reasons,
    }
}

fn view(movement: &BankMovement) -> MovementView {
    let data = &movement.data;
    let counter_account = match (&data.counter_account, &data.counter_bank_code) {
        (Some(account), Some(code)) => Some(format!("{account}/{code}")),
        (account, _) => account.clone(),
    };
    MovementView {
        id: movement.id,
        booked_on: data.booked_on,
        amount: data.amount,
        currency: data.currency.clone(),
        variable_symbol: data.variable_symbol.clone(),
        counter_account,
        counter_name: data.counter_name.clone(),
        message: data.message.clone(),
        user_note: data.user_note.clone(),
        payer_reference: data.payer_reference.clone(),
        kind_text: data.kind_text.clone(),
    }
}

fn audit(
    conn: &Connection,
    actor: Actor,
    movement_id: i64,
    action: &str,
    diff: &serde_json::Value,
) -> Result<()> {
    db::audit::record(
        conn,
        actor,
        "bank_movement",
        &movement_id.to_string(),
        action,
        diff,
    )
}
