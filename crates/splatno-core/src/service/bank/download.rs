//! Asking the bank: verify a token, download movements.
//!
//! Every request has three parts:
//!
//! 1. [`begin`], one transaction: checks the waiting time and reserves the
//!    request. It is committed before anything is sent, so two processes
//!    (desktop app and scheduler) cannot both ask.
//! 2. [`ask`], no transaction: reads the token from the keychain, sends the
//!    request, reads the answer and checks whose account it is.
//! 3. [`finish`], one transaction: stores the result or the error code.

use chrono::{DateTime, Days, Duration, NaiveDate, Utc};
use rusqlite::Connection;
use serde_json::json;

use super::{
    AccountRun, Clock, DateGap, MIN_INTERVAL, SyncReport, audit, load_connected, payments,
    requested_within, token_key,
};
use crate::bank::fio::{self, FioRequest};
use crate::bank::{BankError, SecretStore, Statement, Transport};
use crate::db::{self, Database};
use crate::domain::actor::Actor;
use crate::domain::bank_movement::BankProvider;
use crate::domain::prague_time::prague_day;
use crate::domain::profile::BankAccount;
use crate::error::{Error, Result};
use crate::service::require_not_mcp;

/// How far back a request reaches at most. Fio needs an extra authorisation
/// for data older than 90 days (422); asking for 89 leaves even midnight of
/// the first day inside the limit.
const HISTORY: Days = Days::new(89);
/// Days read again on every sync, for bookings that appear late or
/// backdated. Our own reserve; the document does not say how late they come.
const OVERLAP: Days = Days::new(10);
/// [`sync_due`] asks at most this often. Our own choice.
const DUE_INTERVAL: Duration = Duration::hours(1);

/// Asks the bank for today's movements to check that the token works and
/// belongs to this account. Stores no movement, but uses up the 30 seconds.
pub fn verify(
    db: &mut Database,
    actor: Actor,
    account_id: i64,
    secrets: &dyn SecretStore,
    transport: &dyn Transport,
    clock: Clock<'_>,
) -> Result<()> {
    require_not_mcp(actor, "verify_bank_connection")?;
    let ticket = begin(db, actor, account_id, Purpose::Verify, clock())?;
    let outcome = ask(&ticket, secrets, transport);
    finish(db, actor, &ticket, outcome, clock(), |tx, _, now| {
        db::bank::record_verified(tx, account_id, now)?;
        audit(tx, actor, account_id, "bank_verify", &json!({}))?;
        Ok(Ok(()))
    })
}

/// Downloads new movements of one account. The request runs between two
/// transactions, never inside one.
pub fn sync(
    db: &mut Database,
    actor: Actor,
    account_id: i64,
    secrets: &dyn SecretStore,
    transport: &dyn Transport,
    clock: Clock<'_>,
) -> Result<SyncReport> {
    require_not_mcp(actor, "sync_bank_account")?;
    let ticket = begin(db, actor, account_id, Purpose::Sync, clock())?;
    let outcome = ask(&ticket, secrets, transport);
    finish(db, actor, &ticket, outcome, clock(), |tx, answer, now| {
        store(tx, actor, &ticket, &answer, now)
    })
}

/// Syncs every connected account with a token whose last request is older
/// than an hour. One account's failure does not stop the others.
pub fn sync_due(
    db: &mut Database,
    actor: Actor,
    secrets: &dyn SecretStore,
    transport: &dyn Transport,
    clock: Clock<'_>,
) -> Result<Vec<AccountRun>> {
    require_not_mcp(actor, "sync_bank_accounts")?;
    let now = clock();
    let due: Vec<(i64, String)> = db.read(|tx| {
        let connections = db::bank::connections(tx)?;
        let is_due = |id: i64| {
            connections.iter().any(|c| {
                c.bank_account_id == id
                    && c.provider == BankProvider::Fio
                    && c.token_saved_at.is_some()
                    && !requested_within(c.last_request_at, now, DUE_INTERVAL)
            })
        };
        Ok(db::profile::bank_accounts(tx)?
            .into_iter()
            .filter(|account| is_due(account.id))
            .map(|account| (account.id, account.label))
            .collect())
    })?;
    Ok(due
        .into_iter()
        .map(|(bank_account_id, label)| AccountRun {
            bank_account_id,
            label,
            result: sync(db, actor, bank_account_id, secrets, transport, clock),
        })
        .collect())
}

#[derive(Debug, Clone, Copy)]
enum Purpose {
    Verify,
    Sync,
}

/// A reserved request.
#[derive(Debug)]
struct Ticket {
    account: BankAccount,
    from: NaiveDate,
    to: NaiveDate,
    gap: Option<DateGap>,
    reserved_at: DateTime<Utc>,
    previous_request: Option<DateTime<Utc>>,
}

/// Why there is no usable answer.
#[derive(Debug, Clone, Copy)]
enum Failure {
    /// Nothing was sent, so the 30 seconds are not used up.
    NotSent(BankError),
    Refused(BankError),
}

fn begin(
    db: &mut Database,
    actor: Actor,
    account_id: i64,
    purpose: Purpose,
    now: DateTime<Utc>,
) -> Result<Ticket> {
    db.write(|tx| {
        let (account, connection) = load_connected(tx, account_id)?;
        if requested_within(connection.last_request_at, now, MIN_INTERVAL) {
            return Err(BankError::TooSoon.into());
        }
        let today = prague_day(now);
        let (name, from, gap) = match purpose {
            Purpose::Verify => ("verify", today, None),
            Purpose::Sync => {
                let (from, gap) = window(connection.synced_to, today);
                ("sync", from, gap)
            }
        };
        db::bank::set_last_request(tx, account_id, now)?;
        audit(
            tx,
            actor,
            account_id,
            "bank_request",
            &json!({ "purpose": name, "from": from, "to": today }),
        )?;
        Ok(Ticket {
            account,
            from,
            to: today,
            gap,
            reserved_at: now,
            previous_request: connection.last_request_at,
        })
    })
}

/// The first day to ask for, and the days that can no longer be asked for.
fn window(synced_to: Option<NaiveDate>, today: NaiveDate) -> (NaiveDate, Option<DateGap>) {
    let oldest = today - HISTORY;
    let Some(synced_to) = synced_to else {
        return (oldest, None);
    };
    // Not after today, in case the clock was moved back.
    let from = (synced_to - OVERLAP).max(oldest).min(today);
    let first_missing = synced_to + Days::new(1);
    let gap = (first_missing < oldest).then(|| DateGap {
        from: first_missing,
        to: oldest - Days::new(1),
    });
    (from, gap)
}

fn ask(
    ticket: &Ticket,
    secrets: &dyn SecretStore,
    transport: &dyn Transport,
) -> Result<Statement, Failure> {
    let key =
        token_key(&ticket.account).map_err(|_| Failure::NotSent(BankError::AccountMismatch))?;
    let token = secrets
        .get(&key)
        .map_err(|error| Failure::NotSent(error.into()))?
        .ok_or(Failure::NotSent(BankError::TokenMissing))?;
    let request = FioRequest::new(token, ticket.from, ticket.to);
    let statement = fio::read_reply(transport.get(&request)).map_err(Failure::Refused)?;
    statement
        .belongs_to(&ticket.account)
        .map_err(Failure::Refused)?;
    Ok(statement)
}

/// Records the outcome. `accept` stores a good answer; if it finds that the
/// answer cannot be right, it returns the inner error and must not have
/// written anything.
fn finish<T>(
    db: &mut Database,
    actor: Actor,
    ticket: &Ticket,
    outcome: Result<Statement, Failure>,
    now: DateTime<Utc>,
    accept: impl FnOnce(&Connection, Statement, DateTime<Utc>) -> Result<Result<T, BankError>>,
) -> Result<T> {
    let id = ticket.account.id;
    // The inner result is the caller's; the transaction commits either way,
    // because a failure is recorded too.
    db.write(|tx| {
        // The bank may count its 30 seconds from the answer.
        match outcome {
            Err(Failure::NotSent(_)) => {
                db::bank::release_request(tx, id, ticket.reserved_at, ticket.previous_request)?;
            }
            Ok(_) | Err(Failure::Refused(_)) => db::bank::set_last_request(tx, id, now)?,
        }
        // The user may have disconnected the account during the request.
        if let Err(error) = load_connected(tx, id) {
            return match error {
                Error::Conflict(_) => Ok(Err(Error::Conflict("bank_connection_changed"))),
                other => Err(other),
            };
        }
        let result = match outcome {
            Ok(statement) => accept(tx, statement, now)?,
            Err(Failure::NotSent(error) | Failure::Refused(error)) => Err(error),
        };
        if let Err(error) = result {
            if error == BankError::TokenMissing {
                // A database restored on another computer: its keychain is
                // empty, so stop showing the token as saved.
                db::bank::set_token_saved(tx, id, None)?;
            }
            db::bank::record_error(tx, id, error.code(), now)?;
            audit(
                tx,
                actor,
                id,
                "bank_request_failed",
                &json!({ "code": error.code() }),
            )?;
        }
        Ok(result.map_err(Error::from))
    })?
}

/// Stores the movements that are not stored yet and moves the cursor.
fn store(
    tx: &Connection,
    actor: Actor,
    ticket: &Ticket,
    answer: &Statement,
    now: DateTime<Utc>,
) -> Result<Result<SyncReport, BankError>> {
    let id = ticket.account.id;
    // Compare everything before the first insert: an ID that now has another
    // day, amount or currency means the answer cannot be trusted at all.
    let mut new = Vec::new();
    for movement in &answer.movements {
        match db::bank::stored_twin(tx, id, movement)? {
            None => new.push(movement),
            Some(stored) if stored.data.same_money(movement) => {}
            Some(_) => return Ok(Err(BankError::BadResponse)),
        }
    }
    for movement in &new {
        db::bank::insert_movement(tx, id, movement, now)?;
    }
    db::bank::record_synced(tx, id, now, ticket.to)?;
    let (received, inserted) = (count(answer.movements.len()), count(new.len()));
    audit(
        tx,
        actor,
        id,
        "bank_sync",
        &json!({
            "received": received,
            "inserted": inserted,
            "from": ticket.from,
            "to": ticket.to,
        }),
    )?;
    let (exact, to_check) = payments::count_suggestions(tx, id)?;
    Ok(Ok(SyncReport {
        from: ticket.from,
        to: ticket.to,
        received,
        inserted,
        exact,
        to_check,
        gap: ticket.gap,
    }))
}

pub(super) fn count(len: usize) -> u32 {
    u32::try_from(len).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).expect("valid date")
    }

    #[test]
    fn the_window_never_starts_after_today() {
        let today = date(2026, 12, 15);
        // The clock was a year ahead at the last sync.
        assert_eq!(window(Some(date(2027, 12, 15)), today), (today, None));
        assert_eq!(window(None, today), (date(2026, 9, 17), None));
    }
}
