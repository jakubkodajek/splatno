//! Everything `run-due` does, for the OS scheduler: `splatno run-due`, and
//! `splatno-desktop run-due`, because the desktop installers do not contain
//! the CLI (`docs/scheduling.md`).
//!
//! The lines are a log in English for a scheduler, with stable codes in them,
//! not wording for a window; that is why they may come from core. The caller
//! passes the two streams in, because only a front end may own stdout, and
//! must not panic when nobody reads them any more: a scheduler may close them.

use std::fmt::Arguments;

use chrono::NaiveDate;

use super::{bank, obligations, overview, recurring};
use crate::backup::{self, DueBackup};
use crate::bank::{BankError, SecretStore, Transport};
use crate::db::Database;
use crate::db::overview::OverdueInvoice;
use crate::domain::actor::Actor;
use crate::domain::language::Language;
use crate::domain::obligations::deadlines::Deadline;
use crate::error::Error;
use crate::money::{Amount, Currency};
use crate::output::{format, terminal};

/// Where the steps reach out of the database. The traits let tests stand in
/// for the bank and the keychain.
pub struct Io<'a> {
    pub secrets: &'a dyn SecretStore,
    pub transport: &'a dyn Transport,
    pub clock: bank::Clock<'a>,
    /// Prints one line of output.
    pub out: &'a dyn Fn(Arguments<'_>),
    /// Prints one line of diagnostics.
    pub err: &'a dyn Fn(Arguments<'_>),
}

impl std::fmt::Debug for Io<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Io").finish_non_exhaustive()
    }
}

/// Does every scheduled step, in order. Returns true if all of them
/// succeeded; each one runs even if an earlier one failed. The backup comes
/// after the drafts so it includes them. The bank comes last: the keychain
/// may ask the user for permission and wait without a limit, and nothing
/// else may wait with it.
///
/// Listing what is due is information, not a failure: an overdue invoice
/// never fails the run, so a scheduler reports only real errors.
///
/// Errors are printed as their codes; the programs use [`run_worded`].
pub fn run(db: &mut Database, actor: Actor, today: NaiveDate, io: &Io<'_>) -> bool {
    let word = with_code;
    steps(db, actor, today, &Log { io, word })
}

/// The same with errors in sentences that say what to do, for a log that a
/// person reads.
pub fn run_worded(db: &mut Database, actor: Actor, today: NaiveDate, io: &Io<'_>) -> bool {
    let word = terminal::describe;
    steps(db, actor, today, &Log { io, word })
}

fn steps(db: &mut Database, actor: Actor, today: NaiveDate, log: &Log<'_>) -> bool {
    let steps = [
        create_drafts(db, actor, today, log),
        back_up(db, actor, log),
        list_payments(db, today, log),
        list_obligations(db, today, log),
        sync_accounts(db, actor, log),
    ];
    let ok = steps.iter().all(|ok| *ok);
    if !ok {
        log.err(format_args!(
            "Error: some scheduled work failed; see the messages above"
        ));
    }
    ok
}

/// Where the lines go and how an error is written in them.
struct Log<'a> {
    io: &'a Io<'a>,
    word: fn(&Error) -> String,
}

impl Log<'_> {
    fn out(&self, line: Arguments<'_>) {
        (self.io.out)(line);
    }

    fn err(&self, line: Arguments<'_>) {
        (self.io.err)(line);
    }

    /// Says why a step failed; always false, the step's result.
    fn failed(&self, step: &str, error: &Error) -> bool {
        self.err(format_args!("{step}: {}", (self.word)(error)));
        false
    }
}

fn create_drafts(db: &mut Database, actor: Actor, today: NaiveDate, log: &Log<'_>) -> bool {
    let report = match recurring::run_due(db, actor, today) {
        Ok(report) => report,
        Err(error) => return log.failed("recurring: recurring templates", &error),
    };
    for created in &report.created {
        log.out(format_args!(
            "recurring: draft {} created from \"{}\" for {}",
            created.invoice_id, created.template_name, created.occurrence_on
        ));
    }
    for failure in &report.failed {
        let issues: Vec<String> = failure.issues.iter().map(ToString::to_string).collect();
        log.err(format_args!(
            "recurring: template {} \"{}\" failed ({}){}{}{}",
            failure.template_id,
            failure.template_name,
            failure.code,
            if issues.is_empty() { "" } else { ": " },
            issues.join(", "),
            terminal::hints(&failure.issues)
        ));
    }
    if report.created.is_empty() && report.failed.is_empty() {
        log.out(format_args!("recurring: nothing due"));
    }
    report.failed.is_empty()
}

fn back_up(db: &Database, actor: Actor, log: &Log<'_>) -> bool {
    match backup::run_due_backup(db, actor, (log.io.clock)()) {
        Ok(DueBackup::NotConfigured) => {
            log.err(format_args!("backup: skipped, no backup folder configured"));
            true
        }
        Ok(DueBackup::AlreadyDone { snapshot }) => {
            log.err(format_args!("backup: already done today ({snapshot})"));
            true
        }
        Ok(DueBackup::Done(outcome)) => {
            let report = &outcome.snapshot;
            log.out(format_args!("backup: {}", report.snapshot.path.display()));
            for problem in &report.problems {
                log.out(format_args!("  {problem}"));
            }
            if !report.problems.is_empty() {
                log.err(format_args!(
                    "backup: stored documents do not match their hashes: {}",
                    report.problems.len()
                ));
            }
            report.problems.is_empty()
        }
        Err(error) => log.failed("backup", &error),
    }
}

/// Lists overdue invoices, those due today or tomorrow, and invoices that
/// should be sent soon.
fn list_payments(db: &mut Database, today: NaiveDate, log: &Log<'_>) -> bool {
    let alerts = match overview::payment_alerts(db, today) {
        Ok(alerts) => alerts,
        Err(error) => return log.failed("payments: payment alerts", &error),
    };
    let line = |label: &str, inv: &OverdueInvoice| {
        log.out(format_args!(
            "payments: {label} {} {} due {} {}",
            inv.number,
            inv.customer_name,
            inv.due_date,
            money(inv.total, inv.currency)
        ));
    };
    for inv in &alerts.overdue {
        line("overdue", inv);
    }
    for inv in &alerts.due_soon {
        line("due soon", inv);
    }
    for deadline in &alerts.send_deadlines {
        log.out(format_args!(
            "invoicing: {} {:02}/{} send by {}{} ({})",
            deadline.contact_name,
            deadline.month,
            deadline.year,
            deadline.deadline,
            if deadline.late { ", late" } else { "" },
            deadline.state.as_str()
        ));
    }
    if alerts.is_empty() {
        log.out(format_args!(
            "payments: nothing overdue or due soon, no invoice waiting to be sent"
        ));
    }
    true
}

/// Lists tax and insurance deadlines of the next days. Kinds are the stable
/// codes of `DeadlineKind` (e.g. `health_advance`); amounts are CZK.
fn list_obligations(db: &Database, today: NaiveDate, log: &Log<'_>) -> bool {
    let alerts: Vec<Deadline> = match obligations::obligation_alerts(db, today) {
        Ok(alerts) => alerts,
        Err(error) => return log.failed("obligations: obligation alerts", &error),
    };
    for deadline in &alerts {
        let period = match deadline.period.month {
            Some(month) => format!("{}-{month:02}", deadline.period.year),
            None => deadline.period.year.to_string(),
        };
        let amount = deadline
            .amount
            .map(|amount| format!(" {}", money(amount, Currency::Czk)))
            .unwrap_or_default();
        log.out(format_args!(
            "obligations: {} for {period} due {}{amount}",
            deadline.kind, deadline.date
        ));
    }
    if alerts.is_empty() {
        log.out(format_args!(
            "obligations: nothing due in the next {} days",
            obligations::ALERT_HORIZON_DAYS
        ));
    }
    true
}

/// The bank step alone: every connected account that was not asked within the
/// last hour. Returns false if one failed. Prints nothing when no account is
/// connected, and no names or amounts of movements, because a scheduler
/// keeps the output in its log.
pub fn sync_banks(db: &mut Database, actor: Actor, io: &Io<'_>) -> bool {
    let word = terminal::describe;
    sync_accounts(db, actor, &Log { io, word })
}

fn sync_accounts(db: &mut Database, actor: Actor, log: &Log<'_>) -> bool {
    let io = log.io;
    let runs = match bank::sync_due(db, actor, io.secrets, io.transport, io.clock) {
        Ok(runs) => runs,
        Err(error) => return log.failed("bank", &error),
    };
    let mut ok = true;
    for run in &runs {
        let who = format!("bank: account {} ({})", run.bank_account_id, run.label);
        match &run.result {
            Ok(report) => print_sync(&who, report, io),
            // Another program (the open window) asked a moment ago, so the
            // movements are being downloaded anyway.
            Err(Error::Bank(BankError::TooSoon)) => log.out(format_args!(
                "{who}: asked less than 30 seconds ago, skipped"
            )),
            Err(error) => ok = log.failed(&who, error),
        }
    }
    ok
}

/// What one download brought; `who` names the account.
pub fn print_sync(who: &str, report: &bank::SyncReport, io: &Io<'_>) {
    (io.out)(format_args!(
        "{who}: {} to {}, movements received: {}, new: {}, payments matching an invoice: {}, \
         to check: {}",
        report.from, report.to, report.received, report.inserted, report.exact, report.to_check
    ));
    if let Some(gap) = report.gap {
        (io.out)(format_args!(
            "{who}: {} to {} can no longer be downloaded; check these days in internet banking",
            gap.from, gap.to
        ));
    }
    for movement in &report.changed {
        (io.out)(format_args!(
            "{who}: the bank moved movement {} from {} to {}; Splatno keeps the first day",
            movement.bank_ref, movement.stored_on, movement.reported_on
        ));
    }
}

/// The message with the code that `docs/bank-sync.md` explains.
fn with_code(error: &Error) -> String {
    match error {
        Error::Bank(bank) => format!("{bank} ({})", bank.code()),
        other => other.to_string(),
    }
}

/// Like on an invoice, but with plain spaces, for a log.
fn money(amount: Amount, currency: Currency) -> String {
    format::money(amount, currency, Language::Czech).replace('\u{a0}', " ")
}
