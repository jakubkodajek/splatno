//! Asking the bank: verify a token, download movements.
//!
//! Every request has three parts:
//!
//! 1. [`begin`], one transaction: checks the waiting time and reserves the
//!    request. It is committed before anything is sent, so two processes
//!    (desktop app and scheduler) cannot both ask.
//! 2. [`ask`]: reads the token from the keychain, checks that it is still the
//!    connection's and renews the reservation (a short transaction, because the
//!    keychain may have waited for the user), sends the request, reads the answer and checks whose account it is.
//! 3. [`finish`], one transaction: stores the result or the error code.

use chrono::{DateTime, Days, Duration, NaiveDate, Utc};
use rusqlite::Connection;
use serde_json::json;

use super::{
    AccountRun, ChangedMovement, Clock, DateGap, MIN_INTERVAL, SyncReport, audit, load_connected,
    payments, requested_within, token_key,
};
use crate::bank::fio::{self, FioRequest};
use crate::bank::{BankError, BankToken, SecretStore, Statement, Transport};
use crate::db::{self, Database};
use crate::domain::actor::Actor;
use crate::domain::bank_movement::{BankConnection, BankProvider};
use crate::domain::prague_time::prague_day;
use crate::domain::profile::BankAccount;
use crate::error::{Error, Result};
use crate::service::require_not_mcp;

/// How far back a request reaches at most: 89 calendar days with today. Fio
/// needs an extra authorisation for data older than 90 days (422) and does not
/// say whether it counts days or hours. At the end of a day, midnight 89 days
/// ago is almost 90 x 24 hours back, and more than that after the clocks
/// change in autumn, so 88 is the most that passes either way.
const HISTORY: Days = Days::new(88);
/// Days read again on every sync, for bookings that appear late or
/// backdated. Our own reserve; the document does not say how late they come.
const OVERLAP: Days = Days::new(10);
/// A cursor further ahead of today than this comes from a clock that was
/// wrong (see [`correct_cursor`]). The overlap covers a smaller difference.
/// Our own choice.
const MAX_AHEAD: Days = Days::new(2);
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
    let outcome = ask(db, &ticket, secrets, transport, clock)?;
    finish(db, actor, &ticket, outcome, clock(), |tx, _, _, now| {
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
    let outcome = ask(db, &ticket, secrets, transport, clock)?;
    finish(
        db,
        actor,
        &ticket,
        outcome,
        clock(),
        |tx, stored, answer, now| store(tx, actor, &ticket, stored, &answer, now),
    )
}

/// Whether a failed sync is about the movements asked for. A working token does
/// not bring them, so only a successful sync clears such an error. The others
/// are about reaching the bank, which a successful check disproves.
fn is_about_the_download(error: BankError) -> bool {
    match error {
        BankError::BadResponse
        | BankError::TooManyMovements
        | BankError::HistoryLocked
        | BankError::RequestRefused
        | BankError::MovementChanged { .. } => true,
        BankError::TooSoon
        | BankError::Busy
        | BankError::TokenRejected
        | BankError::Unavailable
        | BankError::AccountMismatch
        | BankError::CurrencyMismatch
        | BankError::TokenMissing
        | BankError::KeychainUnavailable
        | BankError::KeychainLocked => false,
    }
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
    purpose: Purpose,
    account: BankAccount,
    from: NaiveDate,
    to: NaiveDate,
    gap: Option<DateGap>,
    /// Which token the request is made with; `None` if none is saved.
    token_saved_at: Option<DateTime<Utc>>,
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
        let synced_to = correct_cursor(tx, actor, &connection, today)?;
        let (name, from, gap) = match purpose {
            Purpose::Verify => ("verify", today, None),
            Purpose::Sync => {
                let (from, gap) = window(synced_to, today);
                // The clock was ahead at the last success, or it is behind
                // now. Either way the cursor proves little: read everything.
                let doubtful = connection.last_success_at.is_some_and(|at| at > now);
                let from = if doubtful { today - HISTORY } else { from };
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
            purpose,
            account,
            from,
            to: today,
            gap,
            token_saved_at: connection.token_saved_at,
            reserved_at: now,
            previous_request: connection.last_request_at,
        })
    })
}

/// Replaces a cursor that lies in the future: the clock was wrong when it was
/// set. That is stored at once and not after the next success, because once
/// that day has come, the cursor would look right and the days before it would
/// be skipped. The bank's own dates do not depend on our clock, so the day of
/// the newest movement was certainly downloaded. Without a movement nothing is
/// known, and the longest period is as much as can be asked for.
fn correct_cursor(
    tx: &Connection,
    actor: Actor,
    connection: &BankConnection,
    today: NaiveDate,
) -> Result<Option<NaiveDate>> {
    let Some(stored) = connection.synced_to else {
        return Ok(None);
    };
    if known_cursor(Some(stored), today).is_some() {
        return Ok(Some(stored));
    }
    let id = connection.bank_account_id;
    let corrected = db::bank::newest_booking(tx, id)?.unwrap_or(today - HISTORY);
    if corrected != stored {
        db::bank::set_synced_to(tx, id, corrected)?;
        audit(
            tx,
            actor,
            id,
            "reset_cursor",
            &json!({ "from": stored, "to": corrected }),
        )?;
    }
    Ok(Some(corrected))
}

/// The first day to ask for, and the days that can no longer be asked for.
fn window(synced_to: Option<NaiveDate>, today: NaiveDate) -> (NaiveDate, Option<DateGap>) {
    let oldest = today - HISTORY;
    let Some(synced_to) = known_cursor(synced_to, today) else {
        return (oldest, None);
    };
    let from = (synced_to - OVERLAP).max(oldest);
    // The last downloaded day was read only up to the time of that sync, so
    // it belongs to the gap.
    let gap = (synced_to < oldest).then(|| DateGap {
        from: synced_to,
        to: oldest - Days::new(1),
    });
    (from, gap)
}

/// The cursor, unless it lies in the future: then the clock was wrong when it
/// was set, and it says nothing about what was downloaded.
fn known_cursor(synced_to: Option<NaiveDate>, today: NaiveDate) -> Option<NaiveDate> {
    synced_to.filter(|day| *day <= today + MAX_AHEAD)
}

/// The outer error ends the request without a trace: nothing was sent, and the
/// reservation is no longer ours or was given back.
fn ask(
    db: &mut Database,
    ticket: &Ticket,
    secrets: &dyn SecretStore,
    transport: &dyn Transport,
    clock: Clock<'_>,
) -> Result<Result<Statement, Failure>> {
    let token = match read_token(ticket, secrets) {
        Ok(token) => token,
        Err(error) => return Ok(Err(Failure::NotSent(error))),
    };
    // The keychain may have waited for the user, and another program may have
    // asked the bank meanwhile. The 30 seconds count from now.
    // The user may also have removed or replaced the token: then the one just
    // read must not be sent any more.
    let now = clock();
    let id = ticket.account.id;
    db.write(|tx| {
        if still_connected(tx, ticket)?.is_none() {
            db::bank::release_request(tx, id, ticket.reserved_at, ticket.previous_request)?;
            return Ok(Err(Error::Conflict("bank_connection_changed")));
        }
        Ok(
            if db::bank::renew_request(tx, id, ticket.reserved_at, now)? {
                Ok(())
            } else {
                Err(BankError::TooSoon.into())
            },
        )
    })??;
    let request = FioRequest::new(token, ticket.from, ticket.to);
    let answer = fio::read_reply(transport.get(&request)).and_then(|statement| {
        statement.belongs_to(&ticket.account)?;
        Ok(statement)
    });
    Ok(answer.map_err(Failure::Refused))
}

/// The connection, if it still has the provider and the token of the ticket.
fn still_connected(tx: &Connection, ticket: &Ticket) -> Result<Option<BankConnection>> {
    match load_connected(tx, ticket.account.id) {
        Ok((_, stored)) if stored.token_saved_at == ticket.token_saved_at => Ok(Some(stored)),
        Ok(_) | Err(Error::Conflict(_)) => Ok(None),
        Err(other) => Err(other),
    }
}

fn read_token(ticket: &Ticket, secrets: &dyn SecretStore) -> Result<BankToken, BankError> {
    // The keychain may hold a token that this database knows nothing of (an
    // older backup was restored). What Settings do not show is not used.
    if ticket.token_saved_at.is_none() {
        return Err(BankError::TokenMissing);
    }
    let key = token_key(&ticket.account).map_err(|_| BankError::AccountMismatch)?;
    secrets.get(&key)?.ok_or(BankError::TokenMissing)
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
    accept: impl FnOnce(
        &Connection,
        &BankConnection,
        Statement,
        DateTime<Utc>,
    ) -> Result<Result<T, BankError>>,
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
        // The user may have disconnected the account during the request, or
        // saved another token, for which this outcome says nothing.
        let Some(stored) = still_connected(tx, ticket)? else {
            return Ok(Err(Error::Conflict("bank_connection_changed")));
        };
        let result = match outcome {
            Ok(statement) => accept(tx, &stored, statement, now)?,
            Err(Failure::NotSent(error) | Failure::Refused(error)) => Err(error),
        };
        if let Err(error) = result {
            if error == BankError::TokenMissing {
                // A database restored on another computer: its keychain is
                // empty, so stop showing the token as saved.
                db::bank::set_token_saved(tx, id, None)?;
            }
            if matches!(ticket.purpose, Purpose::Sync) && is_about_the_download(error) {
                db::bank::record_download_error(tx, id, error.code(), now)?;
            } else {
                db::bank::record_error(tx, id, error.code(), now)?;
            }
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
    connection: &BankConnection,
    answer: &Statement,
    now: DateTime<Utc>,
) -> Result<Result<SyncReport, BankError>> {
    let id = ticket.account.id;
    // Compare everything before the first insert: an ID that now has another
    // amount or currency means the answer cannot be trusted at all. Another
    // day is only reported, or one correction would stop every sync until the
    // movement leaves the period.
    let mut new = Vec::new();
    let mut changed = Vec::new();
    for movement in &answer.movements {
        match db::bank::stored_twin(tx, id, movement)? {
            None => new.push(movement),
            Some(stored) if !stored.data.same_amount(movement) => {
                return Ok(Err(BankError::MovementChanged {
                    booked_on: stored.data.booked_on,
                }));
            }
            Some(stored) if stored.data.booked_on != movement.booked_on => {
                changed.push(ChangedMovement {
                    bank_ref: movement.bank_ref.clone(),
                    stored_on: stored.data.booked_on,
                    reported_on: movement.booked_on,
                });
            }
            Some(_) => {}
        }
    }
    for movement in &new {
        db::bank::insert_movement(tx, id, movement, now)?;
    }
    // Never back, except from a day that has not come yet: then the clock may
    // be behind now, and a later sync finds the days in between missing.
    let synced_to =
        known_cursor(connection.synced_to, ticket.to).map_or(ticket.to, |day| day.max(ticket.to));
    // Days this answer covers are not missing. That happens only to a gap
    // stored while the clock was wrong; a real one ends before the period.
    // One that starts after the period was not covered. One that reaches from
    // the period into the future loses its end, which has not come yet, or, if
    // the clock is behind, is found again from the cursor set above.
    let old_gap = connection.gap.and_then(|gap| {
        if gap.from > ticket.to {
            Some(gap)
        } else {
            gap.before(ticket.from)
        }
    });
    let gap = match (old_gap, ticket.gap) {
        (Some(old), Some(new)) => Some(old.widened(new)),
        (old, new) => old.or(new),
    };
    db::bank::record_synced(tx, id, now, synced_to, gap)?;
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
        changed,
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
        let oldest = date(2026, 9, 18);
        assert_eq!(window(None, today), (oldest, None));
        // The clock was a year ahead at the last sync, so that day says
        // nothing about what was downloaded.
        assert_eq!(window(Some(date(2027, 12, 15)), today), (oldest, None));
    }

    /// Two days cover a clock corrected by a little; the overlap reads them
    /// again. From the third day on the cursor counts as unknown.
    #[test]
    fn a_cursor_more_than_two_days_ahead_is_unknown() {
        let today = date(2026, 12, 15);
        let from = |synced_to| window(Some(synced_to), today).0;
        assert_eq!(from(date(2026, 12, 16)), date(2026, 12, 6));
        assert_eq!(from(date(2026, 12, 17)), date(2026, 12, 7));
        assert_eq!(from(date(2026, 12, 18)), date(2026, 9, 18));
    }

    /// Fio refuses data "older than 90 days" and does not say whether it
    /// counts days or hours, so the first midnight asked for must pass both
    /// ways, also at the last minute of a day and across a clock change.
    #[test]
    fn the_window_is_never_older_than_90_times_24_hours() {
        // Midnight in Prague is 22:00 or 23:00 UTC of the day before.
        let midnight = |day: NaiveDate| {
            let start = day.and_time(chrono::NaiveTime::MIN).and_utc();
            [2, 1]
                .map(|hours| start - Duration::hours(hours))
                .into_iter()
                .find(|at| prague_day(*at) == day)
                .expect("a midnight")
        };
        let mut today = date(2026, 1, 1);
        while today <= date(2027, 12, 31) {
            let (oldest, _) = window(None, today);
            let now = midnight(today + Days::new(1)) - Duration::minutes(1);
            assert_eq!(prague_day(now), today);
            let age = now - midnight(oldest);
            assert!(
                age <= Duration::hours(90 * 24),
                "{today}: {} hours back",
                age.num_hours()
            );
            today = today + Days::new(1);
        }
    }
}
