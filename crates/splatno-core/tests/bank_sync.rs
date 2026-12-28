//! Connecting a bank account and downloading its movements, against a fake
//! bank, a keychain in memory and a clock set by hand.

mod common;

use std::rc::Rc;

use chrono::{DateTime, Days, Duration, Utc};
use common::bank::*;
use common::*;
use splatno_core::bank::{
    BankError, BankToken, MemorySecretStore, SecretError, SecretStore, TransportFailure,
};
use splatno_core::domain::actor::Actor;
use splatno_core::domain::bank_movement::BankProvider;
use splatno_core::domain::payment_match::MatchKind;
use splatno_core::domain::profile::NewBankAccount;
use splatno_core::error::IssueCode;
use splatno_core::money::Currency;
use splatno_core::service::bank::{self, DateGap, SyncReport};
use splatno_core::{Database, Error, export, service};
use uuid::Uuid;

const STATEMENT: &str = include_str!("fixtures/fio/statement.json");
const EMPTY: &str = include_str!("fixtures/fio/empty.json");
const MAINTENANCE: &str = include_str!("fixtures/fio/maintenance.html");

/// The stored bank data that a refused answer must leave alone.
fn stored(bench: &Bench) -> Vec<(String, String, i64, Option<String>)> {
    let mut stmt = bench
        .db
        .conn()
        .prepare(
            "SELECT bank_ref, booked_on, amount_minor,
                    (SELECT synced_to FROM bank_connections c
                     WHERE c.bank_account_id = m.bank_account_id)
             FROM bank_movements m ORDER BY id",
        )
        .expect("prepare");
    stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .expect("query")
        .collect::<Result<_, _>>()
        .expect("rows")
}

// --- AC-2, AC-3: windows ------------------------------------------------------

#[test]
fn first_sync_asks_for_the_last_90_days() {
    let mut bench = Bench::connected();
    let report = bench.sync(&[]);
    assert_eq!(
        bench.bank.windows(),
        [(date(2026, 9, 18), date(2026, 12, 15))]
    );
    assert_eq!(
        (report.from, report.to),
        (date(2026, 9, 18), date(2026, 12, 15))
    );
    assert_eq!(report.gap, None);
    assert_eq!(bench.connection().synced_to, Some(date(2026, 12, 15)));
    let url = &bench.bank.urls()[0];
    assert!(
        url.ends_with("/2026-09-18/2026-12-15/transactions.json") && url.contains("/periods/"),
        "wrong request"
    );
}

/// The bank counts days in Prague, not in UTC.
#[test]
fn today_is_the_prague_day() {
    for (now, today) in [
        (utc(2026, 12, 31, 22, 59, 0), date(2026, 12, 31)),
        (utc(2026, 12, 31, 23, 30, 0), date(2027, 1, 1)),
        // Summer time: midnight is an hour earlier in UTC.
        (utc(2026, 7, 14, 22, 30, 0), date(2026, 7, 15)),
        (utc(2026, 10, 25, 22, 30, 0), date(2026, 10, 25)),
    ] {
        let mut bench = Bench::connected();
        bench.clock.set(now);
        bench.bank.push_ok(EMPTY);
        bench.sync_now().expect("sync");
        let first = today - Days::new(88);
        assert_eq!(bench.bank.windows(), [(first, today)], "{now}");
    }
}

#[test]
fn later_syncs_read_ten_days_again() {
    let mut bench = Bench::connected();
    bench.sync(&[]);
    bench.clock.advance(Duration::days(1));
    let report = bench.sync(&[]);
    assert_eq!(
        bench.bank.last_window(),
        (date(2026, 12, 5), date(2026, 12, 16))
    );
    assert_eq!(report.gap, None);
    assert_eq!(bench.connection().synced_to, Some(date(2026, 12, 16)));
}

/// After a long pause the window holds 89 calendar days, today included, and
/// days no request can cover any more are reported. The last downloaded day is
/// one of them: it was read only up to the time of that sync.
#[test]
fn long_pauses_are_limited_to_89_days_and_report_the_gap() {
    // Synced up to 2026-12-15 before each pause.
    for (pause, from, to, gap) in [
        // The overlap would start on 5 December.
        (85, date(2026, 12, 12), date(2027, 3, 10), None),
        // The window starts with the last downloaded day.
        (88, date(2026, 12, 15), date(2027, 3, 13), None),
        (
            89,
            date(2026, 12, 16),
            date(2027, 3, 14),
            Some(DateGap {
                from: date(2026, 12, 15),
                to: date(2026, 12, 15),
            }),
        ),
        (
            90,
            date(2026, 12, 17),
            date(2027, 3, 15),
            Some(DateGap {
                from: date(2026, 12, 15),
                to: date(2026, 12, 16),
            }),
        ),
        (
            91,
            date(2026, 12, 18),
            date(2027, 3, 16),
            Some(DateGap {
                from: date(2026, 12, 15),
                to: date(2026, 12, 17),
            }),
        ),
        (
            100,
            date(2026, 12, 27),
            date(2027, 3, 25),
            Some(DateGap {
                from: date(2026, 12, 15),
                to: date(2026, 12, 26),
            }),
        ),
    ] {
        let mut bench = Bench::connected();
        bench.sync(&[]);
        bench.clock.advance(Duration::days(pause));
        let report = bench.sync(&[]);
        assert_eq!(bench.bank.last_window(), (from, to), "after {pause} days");
        assert_eq!((report.from, report.to), (from, to), "after {pause} days");
        assert_eq!(report.gap, gap, "after {pause} days");
    }
}

#[test]
fn a_clock_moved_back_neither_blocks_nor_rewinds() {
    let mut bench = Bench::connected();
    bench.sync(&[]);
    bench.clock.advance(Duration::days(-2));
    bench.bank.push_ok(EMPTY);
    bench.sync_now().expect("the last request is in the future");
    assert_eq!(bench.bank.last_window().1, date(2026, 12, 13));
    assert_eq!(bench.connection().synced_to, Some(date(2026, 12, 15)));
}

/// One sync while the clock was months ahead must not move the cursor to a
/// day that has not come yet: the days until then would never be asked for.
#[test]
fn clock_ahead_once_loses_days_silently() {
    let mut bench = Bench::connected();
    for now in [
        utc(2026, 12, 1, 12, 0, 0),
        utc(2027, 2, 10, 12, 0, 0),
        utc(2026, 12, 15, 12, 0, 0),
    ] {
        bench.clock.set(now);
        bench.bank.push_ok(EMPTY);
        bench.sync_now().expect("sync");
    }
    assert_eq!(
        bench.bank.last_window(),
        (date(2026, 9, 18), date(2026, 12, 15)),
        "the days since 1 December were never downloaded"
    );
    assert_eq!(
        bench.connection().synced_to,
        Some(date(2026, 12, 15)),
        "the cursor is right again"
    );
}

/// One sync with the clock 40 days ahead; then the clock is right, but the bank
/// refuses every request until the false day has passed.
fn sync_with_wrong_clock_then_fail_until_it_comes(rows: &[Row]) -> (Bench, SyncReport) {
    let mut bench = Bench::connected();
    bench.clock.set(utc(2026, 12, 1, 12, 0, 0));
    bench.sync(rows);
    bench.clock.set(utc(2027, 1, 10, 12, 0, 0));
    bench.sync(rows);
    bench.clock.set(utc(2026, 12, 1, 13, 0, 0));
    for _ in 0..39 {
        bench.bank.push_status(500, "");
        let err = bench.sync_now().expect_err("refused");
        assert_eq!(err.code(), "bank_token_rejected");
        bench.clock.advance(Duration::days(1));
    }
    bench.clock.set(utc(2027, 1, 11, 12, 0, 0));
    let report = bench.sync(rows);
    (bench, report)
}

/// A cursor in the future is corrected as soon as it is noticed, or it would
/// look right once its day has come and the days before it would be skipped.
#[test]
fn a_false_cursor_does_not_become_true_with_time() {
    let (mut bench, report) = sync_with_wrong_clock_then_fail_until_it_comes(&[]);
    assert!(
        report.from <= date(2026, 12, 1),
        "2 to 30 December: {report:?}"
    );
    assert_eq!(report.to, date(2027, 1, 11));
    assert_eq!(bench.connection().synced_to, Some(date(2027, 1, 11)));
    // The correction is on record.
    assert_eq!(bench.account_audit("reset_cursor").len(), 1);
}

/// The bank booked a movement on 30 November, so the days until then were
/// downloaded and there is nothing to check by hand.
#[test]
fn a_corrected_cursor_starts_at_the_newest_movement() {
    let movement = row(1, "2026-11-30", "100.00");
    let (mut bench, report) = sync_with_wrong_clock_then_fail_until_it_comes(&[movement]);
    assert_eq!(report.from, date(2026, 11, 20), "ten days are read again");
    assert_eq!(report.gap, None);
    assert_eq!(bench.connection().gap, None);
}

/// Checking the connection notices the false cursor too.
#[test]
fn verifying_corrects_a_false_cursor() {
    let mut bench = Bench::connected();
    for now in [utc(2026, 12, 1, 12, 0, 0), utc(2027, 1, 10, 12, 0, 0)] {
        bench.clock.set(now);
        bench.sync(&[]);
    }
    bench.clock.set(utc(2026, 12, 2, 12, 0, 0));
    bench.bank.push_status(500, "");
    bench.verify_now().expect_err("refused");
    let synced_to = bench.connection().synced_to.expect("a cursor");
    assert!(synced_to <= date(2026, 12, 2), "{synced_to}");
    bench.clock.set(utc(2027, 1, 12, 12, 0, 0));
    assert!(bench.sync(&[]).from <= date(2026, 12, 1));
}

/// Nobody asked the bank for months after the wrong clock, and the gap it
/// found then was cleared. What was not downloaded since is a gap again.
#[test]
fn days_missed_after_a_false_cursor_are_a_gap() {
    let mut bench = Bench::connected();
    let rows = [row(1, "2026-11-30", "100.00")];
    bench.clock.set(utc(2026, 12, 1, 12, 0, 0));
    bench.sync(&rows);
    bench.clock.set(utc(2027, 12, 15, 12, 0, 0));
    bench.sync(&[]);
    let gap = bench.connection().gap.expect("the clock is a year ahead");
    bank::clear_gap(&mut bench.db, Actor::Gui, bench.account, gap).expect("clear");
    bench.clock.set(utc(2027, 4, 10, 12, 0, 0));
    let report = bench.sync(&[]);
    assert_eq!(report.from, date(2027, 1, 12));
    let missed = DateGap {
        from: date(2026, 11, 30),
        to: date(2027, 1, 11),
    };
    assert_eq!(report.gap, Some(missed));
    assert_eq!(bench.connection().gap, Some(missed));
}

/// Shortly before the false day comes, the cursor alone looks right. The last
/// success still lies in the future, so everything is read again.
#[test]
fn a_last_success_in_the_future_reads_everything_again() {
    let mut bench = Bench::connected();
    for now in [
        utc(2026, 12, 1, 12, 0, 0),
        utc(2027, 1, 10, 12, 0, 0),
        utc(2027, 1, 9, 12, 0, 0),
    ] {
        bench.clock.set(now);
        bench.sync(&[]);
    }
    assert!(bench.bank.last_window().0 <= date(2026, 12, 1));
}

// --- The gap stays visible until the user has dealt with it ----------------------

/// The gap as the screens get it: the JSON of the connection.
fn shown_gap(bench: &mut Bench) -> serde_json::Value {
    let view = serde_json::to_value(bench.connection()).expect("json");
    view.get("gap").cloned().unwrap_or_default()
}

/// The sync at the start of the app shows its report to nobody.
#[test]
fn gap_of_the_automatic_sync_stays_visible() {
    let mut bench = Bench::connected();
    bench.sync(&[]);
    assert_eq!(shown_gap(&mut bench), serde_json::Value::Null);
    // Until 14 May 2027; the oldest day to ask for is 15 February.
    bench.clock.advance(Duration::days(150));
    bench.bank.push_ok(EMPTY);
    let clock = Rc::clone(&bench.clock);
    let runs = bank::sync_due(
        &mut bench.db,
        Actor::Gui,
        &*bench.secrets,
        &bench.bank,
        &|| clock.now(),
    )
    .expect("sync_due");
    assert!(runs[0].result.is_ok());

    let gap = serde_json::json!({ "from": "2026-12-15", "to": "2027-02-14" });
    assert_eq!(shown_gap(&mut bench), gap);
    // A later sync has no gap of its own, but those days are still missing.
    assert_eq!(bench.sync(&[]).gap, None);
    assert_eq!(shown_gap(&mut bench), gap);
}

#[test]
fn a_second_gap_widens_the_first() {
    let mut bench = Bench::connected();
    bench.sync(&[]);
    bench.clock.advance(Duration::days(150));
    bench.sync(&[]);
    // Until 22 August 2027; the oldest day to ask for is 26 May.
    bench.clock.advance(Duration::days(100));
    let report = bench.sync(&[]);
    assert_eq!(
        report.gap,
        Some(DateGap {
            from: date(2027, 5, 14),
            to: date(2027, 5, 25),
        }),
        "the report names the new gap only"
    );
    assert_eq!(
        shown_gap(&mut bench),
        serde_json::json!({ "from": "2026-12-15", "to": "2027-05-25" })
    );
}

/// Synced on 15 December and again 150 days later.
fn bench_with_gap() -> (Bench, DateGap) {
    let mut bench = Bench::connected();
    bench.sync(&[]);
    bench.clock.advance(Duration::days(150));
    bench.sync(&[]);
    let gap = bench.connection().gap.expect("gap");
    (bench, gap)
}

#[test]
fn clearing_the_gap_hides_it_and_is_audited() {
    let (mut bench, gap) = bench_with_gap();
    bank::clear_gap(&mut bench.db, Actor::Gui, bench.account, gap).expect("clear");
    assert_eq!(bench.connection().gap, None);
    let entries = bench.account_audit("clear_gap");
    assert_eq!(entries.len(), 1);
    assert_eq!(
        entries[0].diff,
        serde_json::json!({ "from": "2026-12-15", "to": "2027-02-14" })
    );
    bench.sync(&[]);
    assert_eq!(bench.connection().gap, None, "a later sync brought it back");
}

#[test]
fn a_gap_that_grew_since_it_was_shown_is_not_cleared() {
    let (mut bench, seen) = bench_with_gap();
    bench.clock.advance(Duration::days(100));
    bench.sync(&[]);
    let grown = bench.connection().gap;
    let err = bank::clear_gap(&mut bench.db, Actor::Cli, bench.account, seen)
        .expect_err("the user has not seen the new days");
    assert_eq!(err.code(), "bank_gap_changed");
    assert_ne!(grown, Some(seen));
    assert_eq!(bench.connection().gap, grown);
    assert_eq!(bench.account_audit("clear_gap").len(), 0);
}

#[test]
fn clearing_without_a_gap_changes_nothing() {
    let (mut bench, gap) = bench_with_gap();
    let clear = |bench: &mut Bench| {
        bank::clear_gap(&mut bench.db, Actor::Gui, bench.account, gap).expect("clear");
    };
    clear(&mut bench);
    clear(&mut bench); // a second window that still showed it
    assert_eq!(bench.account_audit("clear_gap").len(), 1);
    let unknown = bank::clear_gap(&mut bench.db, Actor::Gui, 999, gap);
    assert_eq!(unknown.expect_err("no such account").code(), "not_found");
}

/// A sync while the clock is a year ahead finds a gap of months that have not
/// come yet. The next sync with the right clock downloads those days.
#[test]
fn a_gap_found_with_the_clock_far_ahead_goes_away() {
    let mut bench = Bench::connected();
    for now in [
        utc(2026, 12, 1, 12, 0, 0),
        utc(2027, 12, 15, 12, 0, 0),
        utc(2026, 12, 15, 12, 0, 0),
    ] {
        bench.clock.set(now);
        bench.bank.push_ok(EMPTY);
        bench.sync_now().expect("sync");
    }
    let view = bench.connection();
    assert_eq!(view.gap, None);
    assert_eq!(view.synced_to, Some(date(2026, 12, 15)));
}

/// The clock is months behind and the bank answers all the same (the history
/// is unlocked): those days were not in the answer.
#[test]
fn a_gap_after_the_downloaded_days_stays() {
    let mut bench = Bench::connected();
    for now in [utc(2026, 6, 1, 12, 0, 0), utc(2026, 12, 15, 12, 0, 0)] {
        bench.clock.set(now);
        bench.sync(&[]);
    }
    let gap = Some(DateGap {
        from: date(2026, 6, 1),
        to: date(2026, 9, 17),
    });
    assert_eq!(bench.connection().gap, gap);
    bench.clock.set(utc(2026, 5, 15, 12, 0, 0));
    bench.sync(&[]);
    assert_eq!(bench.connection().gap, gap);
}

/// The clock stops inside the gap. Nothing may be lost for good: the days
/// after it are missing again once the clock is right.
#[test]
fn a_gap_cut_by_a_clock_behind_comes_back() {
    let mut bench = Bench::connected();
    let rows = [row(1, "2026-12-10", "100.00")];
    for now in [
        utc(2026, 6, 1, 12, 0, 0),
        utc(2026, 12, 15, 12, 0, 0),
        utc(2026, 8, 1, 12, 0, 0),
        utc(2026, 12, 16, 12, 0, 0),
    ] {
        bench.clock.set(now);
        bench.sync(if now > noon() { &rows } else { &[] });
    }
    let gap = bench.connection().gap.expect("still missing");
    assert!(
        gap.from <= date(2026, 8, 2) && gap.to >= date(2026, 9, 17),
        "{gap:?}"
    );
}

/// Only the part that was downloaded since goes away.
#[test]
fn a_real_gap_survives_a_wrong_clock() {
    let mut bench = Bench::connected();
    for now in [
        utc(2026, 6, 1, 12, 0, 0),
        utc(2027, 12, 15, 12, 0, 0),
        utc(2026, 12, 15, 12, 0, 0),
    ] {
        bench.clock.set(now);
        bench.bank.push_ok(EMPTY);
        bench.sync_now().expect("sync");
    }
    assert_eq!(
        bench.connection().gap,
        Some(DateGap {
            from: date(2026, 6, 1),
            to: date(2026, 9, 17),
        })
    );
}

// --- AC-4: one request per 30 seconds ------------------------------------------

#[test]
fn a_second_request_waits_31_seconds() {
    let mut bench = Bench::connected();
    bench.sync(&[]);
    for seconds in [0, 1, 29] {
        bench.clock.advance(Duration::seconds(seconds));
        assert_eq!(
            bench.sync_now().expect_err("too soon").code(),
            "bank_too_soon"
        );
        assert_eq!(
            bench.verify_now().expect_err("too soon").code(),
            "bank_too_soon"
        );
    }
    // 30 seconds after the last request, still inside the margin.
    assert_eq!(bench.bank.calls(), 1);
    bench.clock.advance(Duration::seconds(1));
    bench.bank.push_ok(EMPTY);
    bench.sync_now().expect("31 seconds are enough");
    assert_eq!(bench.bank.calls(), 2);
}

/// The bank may count from when it answered, so the wait starts at the end
/// of the request.
#[test]
fn the_wait_starts_when_the_request_ends() {
    let mut bench = Bench::connected();
    let clock = Rc::clone(&bench.clock);
    bench
        .bank
        .during_request(move || clock.advance(Duration::seconds(20)));
    bench.sync(&[]);
    bench.clock.advance(Duration::seconds(30));
    assert_eq!(
        bench.sync_now().expect_err("too soon").code(),
        "bank_too_soon"
    );
    bench.clock.advance(Duration::seconds(1));
    bench.bank.push_ok(EMPTY);
    bench.sync_now().expect("31 seconds after the answer");
}

#[test]
fn a_failed_request_also_starts_the_wait() {
    let mut bench = Bench::connected();
    for outcome in [
        Err(TransportFailure::Unavailable),
        Ok(splatno_core::bank::Reply {
            status: 503,
            body: Vec::new(),
        }),
    ] {
        bench.clock.advance(Duration::minutes(1));
        bench.bank.push(outcome);
        assert_eq!(
            bench.sync_now().expect_err("down").code(),
            "bank_unavailable"
        );
        let calls = bench.bank.calls();
        bench.clock.advance(Duration::seconds(30));
        assert_eq!(
            bench.sync_now().expect_err("too soon").code(),
            "bank_too_soon"
        );
        assert_eq!(bench.bank.calls(), calls);
    }
}

/// The countdown in the app: shown only while a request would be refused.
#[test]
fn the_view_says_when_the_bank_may_be_asked_again() {
    let mut bench = Bench::connected();
    let next_at = |bench: &mut Bench, now| {
        bank::connections_at(&mut bench.db, Actor::Gui, now).expect("connections")[0]
            .next_request_at
    };
    assert_eq!(next_at(&mut bench, noon()), None, "never asked");
    bench.sync(&[]);
    let asked = bench.clock.now();
    let allowed = asked + Duration::seconds(31);
    assert_eq!(next_at(&mut bench, asked), Some(allowed));
    assert_eq!(
        next_at(&mut bench, asked + Duration::seconds(30)),
        Some(allowed)
    );
    assert_eq!(next_at(&mut bench, allowed), None);
    // The clock was moved back: no wait of hours.
    assert_eq!(next_at(&mut bench, asked - Duration::hours(1)), None);
}

#[test]
fn verifying_and_changing_the_token_do_not_shorten_the_wait() {
    let mut bench = Bench::connected();
    bench.bank.push_ok(EMPTY);
    bench.verify_now().expect("verify");
    bank::save_token(
        &mut bench.db,
        Actor::Gui,
        bench.account,
        OTHER_TOKEN,
        &*bench.secrets,
    )
    .expect("new token");
    assert_eq!(
        bench.sync_now().expect_err("too soon").code(),
        "bank_too_soon"
    );
    bench.clock.advance(Duration::seconds(31));
    bench.bank.push_ok(EMPTY);
    bench.sync_now().expect("sync");
    assert!(bench.bank.urls()[1].contains(OTHER_TOKEN));
}

// --- A keychain that waits for the user ----------------------------------------------

/// The prompt has no time limit. Meanwhile another program may have asked the
/// bank, and then this request must not follow a second later.
#[test]
fn requests_stay_31_seconds_apart_when_the_keychain_waits() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("splatno.db");
    let mut bench = Bench::connected_at(&path);
    bench.bank.push_ok(EMPTY);
    bench.bank.push_ok(EMPTY); // used only if the second request goes out
    let (account, clock) = (bench.account, Rc::clone(&bench.clock));
    let (secrets, transport) = (&*bench.secrets, &bench.bank);
    let now = || clock.now();
    let during = || {
        clock.advance(Duration::seconds(40)); // the user reads the prompt
        let mut db = Database::open(&path).expect("open second connection");
        bank::sync(&mut db, Actor::Cli, account, secrets, transport, &now)
            .expect("the reservation is 40 seconds old");
        clock.advance(Duration::seconds(1)); // and confirms it
    };
    let slow = SlowSecretStore {
        inner: secrets,
        during: &during,
    };
    let result = bank::sync(&mut bench.db, Actor::Gui, account, &slow, transport, &now);
    assert_eq!(transport.calls(), 1, "two requests one second apart");
    assert_eq!(result.expect_err("too soon").code(), "bank_too_soon");
    drop(bench);
}

/// The other order: the slow program is sending when another one starts.
#[test]
fn a_reservation_counts_from_after_the_keychain_prompt() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("splatno.db");
    let mut bench = Bench::connected_at(&path);
    let seen = Rc::new(std::cell::RefCell::new(None));
    let (hook_seen, hook_path) = (Rc::clone(&seen), path.clone());
    let (hook_clock, hook_secrets) = (Rc::clone(&bench.clock), Rc::clone(&bench.secrets));
    let (account, clock) = (bench.account, Rc::clone(&bench.clock));
    bench.bank.during_request(move || {
        let mut db = Database::open(&hook_path).expect("open second connection");
        let other_bank = FakeTransport::default();
        other_bank.push_ok(EMPTY);
        let result = bank::sync(
            &mut db,
            Actor::Cli,
            account,
            &*hook_secrets,
            &other_bank,
            &|| hook_clock.now(),
        );
        *hook_seen.borrow_mut() =
            Some((result.map(drop).map_err(|e| e.code()), other_bank.calls()));
    });
    bench.bank.push_ok(EMPTY);
    let during = || clock.advance(Duration::seconds(40));
    let slow = SlowSecretStore {
        inner: &*bench.secrets,
        during: &during,
    };
    bank::sync(
        &mut bench.db,
        Actor::Gui,
        account,
        &slow,
        &bench.bank,
        &|| clock.now(),
    )
    .expect("nobody else asked during the prompt");
    let (second, calls) = seen.borrow_mut().take().expect("the hook ran");
    assert_eq!((second, calls), (Err("bank_too_soon"), 0));
    drop(bench);
}

// --- AC-4, AC-12: two connections -------------------------------------------------

/// While the request is on its way another process can write, and it already
/// sees that a request was made.
#[test]
fn no_transaction_is_open_during_the_request() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("splatno.db");
    let mut bench = Bench::connected_at(&path);

    let other = Rc::new(std::cell::RefCell::new(None));
    let (seen, clock, secrets) = (
        Rc::clone(&other),
        Rc::clone(&bench.clock),
        Rc::clone(&bench.secrets),
    );
    let account = bench.account;
    let hook_path = path.clone();
    bench.bank.during_request(move || {
        let mut db = Database::open(&hook_path).expect("open second connection");
        service::contacts::create_contact(&mut db, Actor::Cli, demo_customer())
            .expect("the write lock is free");
        let idle_bank = FakeTransport::default();
        let second = bank::sync(&mut db, Actor::Cli, account, &*secrets, &idle_bank, &|| {
            clock.now()
        });
        *seen.borrow_mut() = Some((second.map_err(|e| e.code()), idle_bank.calls()));
    });
    bench.sync(&[row(1, "2026-12-10", "100.00")]);
    let (second, calls) = other.borrow_mut().take().expect("the hook ran");
    assert_eq!(second, Err("bank_too_soon"));
    assert_eq!(calls, 0);
    assert_eq!(bench.count("contacts"), 2);
    assert_eq!(bench.count("bank_movements"), 1);
    drop(bench); // closes the file before the folder goes (Windows)
}

#[test]
fn a_connection_removed_during_the_request_stores_nothing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("splatno.db");
    let mut bench = Bench::connected_at(&path);
    let (hook_path, secrets, account) = (path.clone(), Rc::clone(&bench.secrets), bench.account);
    bench.bank.during_request(move || {
        let mut db = Database::open(&hook_path).expect("open second connection");
        bank::set_provider(&mut db, Actor::Gui, account, BankProvider::None, &*secrets)
            .expect("disconnect");
    });
    let err = bench
        .try_sync(&[row(1, "2026-12-10", "100.00")])
        .expect_err("disconnected meanwhile");
    assert_eq!(err.code(), "bank_connection_changed");
    assert_eq!(bench.count("bank_movements"), 0);
    assert_eq!(bench.connection().synced_to, None);
    drop(bench);
}

/// The answer belongs to the token that was sent, not to the one saved since.
#[test]
fn replacing_the_token_during_a_request_does_not_verify_the_new_one() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("splatno.db");
    let mut bench = Bench::connected_at(&path);
    let (hook_path, secrets, account) = (path.clone(), Rc::clone(&bench.secrets), bench.account);
    bench.bank.during_request(move || {
        let mut db = Database::open(&hook_path).expect("open second connection");
        bank::save_token(&mut db, Actor::Gui, account, OTHER_TOKEN, &*secrets).expect("replace");
    });
    // Neither the old token's success nor its refusal is the new one's.
    for status in [200, 500] {
        bench.clock.advance(Duration::minutes(1));
        bench.bank.push_status(status, EMPTY);
        let result = bench.verify_now();
        let view = bench.connection();
        assert_eq!(view.verified_at, None, "the new token was never sent");
        assert_eq!(view.last_error, None, "status {status}");
        assert!(view.token_set);
        assert_eq!(
            result.expect_err("replaced meanwhile").code(),
            "bank_connection_changed"
        );
    }
    drop(bench);
}

/// While the keychain asks the user, another window may take the token away. A
/// token the user has removed or replaced must not be sent any more.
#[test]
fn a_token_taken_away_during_the_keychain_prompt_is_not_sent() {
    type Change = fn(&mut Database, i64, &dyn SecretStore) -> splatno_core::Result<()>;
    let changes: [(&str, Change); 3] = [
        ("removed", |db, account, secrets| {
            bank::remove_token(db, Actor::Gui, account, secrets).map(drop)
        }),
        ("disconnected", |db, account, secrets| {
            bank::set_provider(db, Actor::Gui, account, BankProvider::None, secrets).map(drop)
        }),
        ("replaced", |db, account, secrets| {
            bank::save_token(db, Actor::Gui, account, OTHER_TOKEN, secrets)
        }),
    ];
    for (what, change) in changes {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("splatno.db");
        let mut bench = Bench::connected_at(&path);
        let (account, clock) = (bench.account, Rc::clone(&bench.clock));
        let during = || {
            let mut db = Database::open(&path).expect("open second connection");
            change(&mut db, account, &*bench.secrets).expect("change");
        };
        let slow = SlowSecretStore {
            inner: &*bench.secrets,
            during: &during,
        };
        bench.bank.push_ok(EMPTY);
        let err = bank::sync(
            &mut bench.db,
            Actor::Gui,
            account,
            &slow,
            &bench.bank,
            &|| clock.now(),
        )
        .expect_err("the connection changed");
        assert_eq!(bench.bank.calls(), 0, "{what}: the old token was sent");
        assert_eq!(err.code(), "bank_connection_changed", "{what}");
        let view = bench.connection();
        assert_eq!(view.last_error, None, "{what}");
        assert_eq!(view.next_request_at, None, "{what}: nothing was sent");
        drop(bench);
    }
}

/// "The keychain is empty" was true before the token was saved.
#[test]
fn a_token_saved_meanwhile_stays_marked_as_saved() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("splatno.db");
    let mut bench = Bench::connected_at(&path);
    bench.secrets.delete(TOKEN_KEY).expect("empty the keychain");
    let (account, clock) = (bench.account, Rc::clone(&bench.clock));
    let during = || {
        let mut db = Database::open(&path).expect("open second connection");
        bank::save_token(&mut db, Actor::Gui, account, TOKEN, &*bench.secrets).expect("save");
    };
    let slow = SlowSecretStore {
        inner: &*bench.secrets,
        during: &during,
    };
    let err = bank::sync(
        &mut bench.db,
        Actor::Cli,
        account,
        &slow,
        &bench.bank,
        &|| clock.now(),
    )
    .expect_err("no token was there yet");
    let view = bench.connection();
    assert!(view.token_set, "automatic sync would skip this account");
    assert_eq!(view.last_error, None);
    assert_eq!(err.code(), "bank_connection_changed");
    drop(bench);
}

// --- AC-5: every refusal has its code and changes nothing ----------------------------

#[test]
fn a_refused_sync_changes_only_the_last_error() {
    let mut bench = Bench::connected();
    bench.sync(&[row(1, "2026-12-10", "100.00")]);
    let before = stored(&bench);
    let last_success = bench.connection().last_success_at;
    assert!(last_success.is_some());

    let new_movement = answer(&[row(2, "2026-12-11", "200.00")]);
    for (status, body, code) in [
        (404, "", "bank_request_refused"),
        (409, "", "bank_busy"),
        (413, "", "bank_too_many_movements"),
        (422, "", "bank_history_locked"),
        (500, "", "bank_token_rejected"),
        (503, "", "bank_unavailable"),
        (302, "", "bank_unavailable"),
        // A refusal whose body looks like an answer is still a refusal.
        (500, new_movement.as_str(), "bank_token_rejected"),
        (200, MAINTENANCE, "bank_bad_response"),
        (200, "", "bank_bad_response"),
    ] {
        bench.clock.advance(Duration::minutes(1));
        bench.bank.push_status(status, body);
        assert_eq!(bench.sync_now().expect_err("refused").code(), code);
        let view = bench.connection();
        assert_eq!(view.last_error.as_deref(), Some(code), "status {status}");
        assert_eq!(view.last_error_at, Some(bench.clock.now()));
        assert_eq!(view.last_success_at, last_success);
        assert_eq!(stored(&bench), before, "status {status}");
    }
    for (failure, code) in [
        (TransportFailure::Unavailable, "bank_unavailable"),
        (TransportFailure::TooLarge, "bank_bad_response"),
    ] {
        bench.clock.advance(Duration::minutes(1));
        bench.bank.push(Err(failure));
        assert_eq!(bench.sync_now().expect_err("refused").code(), code);
        assert_eq!(bench.connection().last_error.as_deref(), Some(code));
        assert_eq!(stored(&bench), before);
    }

    // The next success clears the error.
    bench.sync(&[row(2, "2026-12-11", "200.00")]);
    let view = bench.connection();
    assert_eq!((view.last_error, view.last_error_at), (None, None));
    assert_eq!(bench.count("bank_movements"), 2);
}

/// Verifying downloads nothing, so it cannot clear an error about the
/// download itself. An error about the token is another matter.
#[test]
fn verifying_does_not_hide_a_failed_download() {
    for (status, code, kept) in [
        (200, "bank_bad_response", true),
        (413, "bank_too_many_movements", true),
        (422, "bank_history_locked", true),
        (500, "bank_token_rejected", false),
    ] {
        let mut bench = Bench::connected();
        bench.bank.push_status(status, "{}");
        assert_eq!(bench.sync_now().expect_err("refused").code(), code);
        bench.clock.advance(Duration::minutes(1));
        bench.bank.push_ok(EMPTY);
        bench.verify_now().expect("verify");
        let view = bench.connection();
        assert_eq!(view.last_error.as_deref(), kept.then_some(code), "{code}");
        assert_eq!(view.last_error_at, kept.then(noon), "{code}");
        assert_eq!(view.verified_at, Some(bench.clock.now()), "{code}");
        // A successful download clears it.
        bench.sync(&[]);
        assert_eq!(bench.connection().last_error, None, "{code}");
    }
}

/// Connected, one movement stored, and the last sync was refused because the
/// bank now reports another amount for it.
fn bench_with_changed_movement() -> Bench {
    let mut bench = Bench::connected();
    bench.sync(&[row(1, "2026-12-10", "100.00")]);
    let err = bench
        .try_sync(&[row(1, "2026-12-10", "200.00")])
        .expect_err("another amount");
    assert_eq!(err.code(), "bank_movement_changed");
    bench
}

#[test]
fn verifying_does_not_hide_a_changed_movement() {
    let mut bench = bench_with_changed_movement();
    bench.clock.advance(Duration::minutes(1));
    bench.bank.push_ok(EMPTY);
    bench.verify_now().expect("verify");
    let view = bench.connection();
    assert_eq!(view.last_error.as_deref(), Some("bank_movement_changed"));
    assert_eq!((view.earlier_error, view.earlier_error_at), (None, None));
}

/// A failure says nothing about an older failed download, so both are shown
/// until each is over.
#[test]
fn a_failed_then_good_verify_does_not_hide_a_failed_download() {
    for (status, code) in [
        (200, "bank_bad_response"),
        (500, "bank_token_rejected"),
        (503, "bank_unavailable"),
    ] {
        let mut bench = bench_with_changed_movement();
        let failed_at = bench.clock.now();
        bench.clock.advance(Duration::minutes(1));
        bench.bank.push_status(status, "");
        assert_eq!(bench.verify_now().expect_err("refused").code(), code);
        let view = bench.connection();
        assert_eq!(view.last_error.as_deref(), Some(code));
        assert_eq!(view.last_error_at, Some(bench.clock.now()));
        assert_eq!(view.earlier_error.as_deref(), Some("bank_movement_changed"));
        assert_eq!(view.earlier_error_at, Some(failed_at));

        bench.clock.advance(Duration::minutes(1));
        bench.bank.push_ok(EMPTY);
        bench.verify_now().expect("verify");
        let view = bench.connection();
        assert_eq!(view.last_error.as_deref(), Some("bank_movement_changed"));
        assert_eq!(view.last_error_at, Some(failed_at));
        assert_eq!(view.earlier_error, None);

        bench.sync(&[]);
        assert_eq!(bench.connection().last_error, None, "a download clears it");
    }
}

/// The same for a sync that did not get as far as the movements.
#[test]
fn an_outage_does_not_replace_a_failed_download() {
    let mut bench = bench_with_changed_movement();
    bench.clock.advance(Duration::minutes(1));
    bench.bank.push_status(503, "");
    bench.sync_now().expect_err("outage");
    bench.clock.advance(Duration::minutes(1));
    bench.bank.push_ok(EMPTY);
    bench.verify_now().expect("verify");
    assert_eq!(
        bench.connection().last_error.as_deref(),
        Some("bank_movement_changed")
    );
}

#[test]
fn saving_a_token_does_not_hide_a_failed_download() {
    let mut bench = bench_with_changed_movement();
    bench.clock.advance(Duration::minutes(1));
    bench.bank.push_status(500, "");
    bench.verify_now().expect_err("the token has expired");
    let account = bench.account;
    let secrets = Rc::clone(&bench.secrets);
    bank::save_token(&mut bench.db, Actor::Gui, account, OTHER_TOKEN, &*secrets).expect("save");
    let view = bench.connection();
    assert_eq!(view.last_error.as_deref(), Some("bank_movement_changed"));
    assert_eq!(view.earlier_error, None, "the old token's error is over");

    bench.clock.advance(Duration::minutes(1));
    bench.bank.push_ok(EMPTY);
    bench.verify_now().expect("verify");
    assert_eq!(
        bench.connection().last_error.as_deref(),
        Some("bank_movement_changed")
    );
}

/// An answer the check could not read is an error of the check, although the
/// same code from a sync is about the download.
#[test]
fn a_good_verify_clears_the_error_of_a_bad_verify() {
    for (status, body) in [(200, MAINTENANCE), (404, ""), (422, ""), (503, "")] {
        let mut bench = Bench::connected();
        bench.sync(&[]);
        bench.clock.advance(Duration::minutes(1));
        bench.bank.push_status(status, body);
        let err = bench.verify_now().expect_err("refused");
        assert_eq!(bench.connection().last_error.as_deref(), Some(err.code()));
        bench.clock.advance(Duration::minutes(1));
        bench.bank.push_ok(EMPTY);
        bench.verify_now().expect("verify");
        assert_eq!(bench.connection().last_error, None, "status {status}");
    }
}

// --- AC-8, AC-9: what is stored -------------------------------------------------------

#[test]
fn the_documented_answer_is_stored() {
    let mut bench = Bench::connected();
    bench.bank.push_ok(STATEMENT);
    let report = bench.sync_now().expect("sync");
    assert_eq!((report.received, report.inserted), (3, 3));
    let stored: Vec<_> = stored(&bench)
        .into_iter()
        .map(|r| (r.0, r.1, r.2))
        .collect();
    assert_eq!(
        stored,
        [
            ("1148734530".into(), "2026-12-10".into(), 850_000),
            ("1148734531".into(), "2026-12-11".into(), -125_001),
            ("1148734532".into(), "2026-12-11".into(), -1_000),
        ]
    );
    let unmatched = bench.overview().unmatched;
    assert_eq!(unmatched.len(), 1, "outgoing movements are not listed");
    let view = &unmatched[0].movement;
    assert_eq!(view.counter_account.as_deref(), Some("1234567890/9999"));
    assert_eq!(view.counter_name.as_deref(), Some("Odběratel s.r.o."));
    assert_eq!(view.message.as_deref(), Some("Faktura 20260001"));
    assert_eq!(view.payer_reference.as_deref(), Some("OBJ-7"));
    assert_eq!(view.kind_text, "Bezhotovostní příjem");
}

#[test]
fn an_empty_period_is_a_successful_sync() {
    let mut bench = Bench::connected();
    bench.bank.push_ok(EMPTY);
    let report = bench.sync_now().expect("sync");
    assert_eq!((report.received, report.inserted), (0, 0));
    assert_eq!((report.exact, report.to_check), (0, 0));
    let view = bench.connection();
    assert_eq!(view.synced_to, Some(date(2026, 12, 15)));
    assert_eq!(view.last_success_at, Some(noon()));
    assert_eq!(view.verified_at, Some(noon()));
}

#[test]
fn one_unreadable_movement_refuses_the_whole_answer() {
    let mut bench = Bench::connected();
    let err = bench
        .try_sync(&[
            row(1, "2026-12-10", "100.00"),
            row(2, "2026-12-10", "0.005"),
            row(3, "2026-12-10", "300.00"),
        ])
        .expect_err("unreadable amount");
    assert_eq!(err.code(), "bank_bad_response");
    assert_eq!(bench.count("bank_movements"), 0);
    assert_eq!(bench.connection().synced_to, None);
}

/// AC-34: what reaches the database is already clean.
#[test]
fn bank_text_is_stored_cleaned() {
    let mut bench = Bench::connected();
    bench.sync(&[row(1, "2026-12-10", "100.00")
        .text(10, "Od\u{202E}b\u{200B}ěratel\u{0007}<b>x</b>")
        .text(16, "  line\r\nbreak ")]);
    let movement = &bench.overview().unmatched[0].movement;
    assert_eq!(movement.counter_name.as_deref(), Some("Odběratel <b>x</b>"));
    let message = movement.message.as_deref().expect("message");
    assert!(!message.chars().any(char::is_control), "{message:?}");
    assert_eq!(
        message.split_whitespace().collect::<Vec<_>>(),
        ["line", "break"]
    );
}

// --- AC-10: the right account ------------------------------------------------------------

#[test]
fn an_answer_for_another_account_stores_nothing() {
    let rows = [row(1, "2026-12-10", "100.00")];
    for (body, code) in [
        (
            answer_for(OTHER_ACCOUNT, OTHER_IBAN, "CZK", &rows),
            "bank_account_mismatch",
        ),
        (
            answer_for(ACCOUNT, IBAN, "EUR", &rows),
            "bank_currency_mismatch",
        ),
    ] {
        let mut bench = Bench::connected();
        bench.bank.push_ok(body.clone());
        assert_eq!(bench.sync_now().expect_err("mismatch").code(), code);
        bench.clock.advance(Duration::minutes(1));
        bench.bank.push_ok(body);
        assert_eq!(bench.verify_now().expect_err("mismatch").code(), code);
        assert_eq!(bench.count("bank_movements"), 0);
        let view = bench.connection();
        assert_eq!((view.synced_to, view.verified_at), (None, None));
        assert_eq!(view.last_error.as_deref(), Some(code));
    }
}

#[test]
fn verify_asks_for_today_and_stores_no_movement() {
    let mut bench = Bench::connected();
    bench
        .bank
        .push_ok(answer(&[row(1, "2026-12-15", "100.00")]));
    bench.verify_now().expect("verify");
    assert_eq!(
        bench.bank.windows(),
        [(date(2026, 12, 15), date(2026, 12, 15))]
    );
    assert_eq!(bench.count("bank_movements"), 0);
    let view = bench.connection();
    assert_eq!(view.verified_at, Some(noon()));
    assert_eq!(view.synced_to, None, "verifying downloads nothing");
    assert_eq!(bench.account_audit("bank_verify").len(), 1);

    // The first real sync still covers the whole window.
    bench.sync(&[]);
    assert_eq!(bench.bank.last_window().0, date(2026, 9, 18));
}

// --- AC-11: the same answer again -----------------------------------------------------------

#[test]
fn the_same_answer_twice_adds_nothing() {
    let mut bench = Bench::connected();
    let invoice = bench.issue("8500.00", date(2026, 12, 1));
    let vs = invoice.variable_symbol.clone().expect("vs");
    let rows = [
        row(1, "2026-12-10", "8500.00").vs(&vs),
        row(2, "2026-12-11", "-50.00"),
    ];
    let first = bench.sync(&rows);
    assert_eq!((first.received, first.inserted, first.exact), (2, 2, 1));
    let before = (stored(&bench), bench.overview());
    let second = bench.sync(&rows);
    assert_eq!((second.received, second.inserted, second.exact), (2, 0, 1));
    assert_eq!((stored(&bench), bench.overview()), before);
}

/// Texts may change between downloads; the first version stays, because the
/// row is immutable.
#[test]
fn a_changed_text_is_ignored_but_changed_money_is_refused() {
    let mut bench = Bench::connected();
    bench.sync(&[row(1, "2026-12-10", "100.00").text(16, "first")]);
    let report = bench.sync(&[row(1, "2026-12-10", "100.00").text(16, "second")]);
    assert_eq!(report.inserted, 0);
    assert_eq!(
        bench.overview().unmatched[0].movement.message.as_deref(),
        Some("first")
    );

    let before = stored(&bench);
    for changed in [
        row(1, "2026-12-10", "100.01"),
        row(1, "2026-12-10", "100.00").text(14, "EUR"),
    ] {
        let err = bench
            .try_sync(&[row(2, "2026-12-12", "5.00"), changed])
            .expect_err("the bank contradicts itself");
        assert_eq!(err.code(), "bank_movement_changed");
        assert_eq!(stored(&bench), before, "nothing of the answer is kept");
    }
}

/// A movement the bank later books on another day must not stop every sync
/// until it leaves the window. The stored row stays, and the report names the
/// stored day and the new one.
#[test]
fn one_corrected_movement_does_not_stop_all_later_syncs() {
    let mut bench = Bench::connected();
    bench.sync(&[row(1, "2026-12-10", "100.00")]);
    let corrected = row(1, "2026-12-11", "100.00");
    let result = bench.try_sync(&[corrected.clone(), row(2, "2026-12-12", "5.00")]);
    let report = result.expect("another day is reported, not refused");
    assert_eq!((report.received, report.inserted), (2, 1));
    let shown = serde_json::to_string(&report).expect("json");
    for day in ["2026-12-10", "2026-12-11"] {
        assert!(shown.contains(day), "{day} missing in {shown}");
    }
    let days: Vec<_> = stored(&bench).into_iter().map(|r| (r.0, r.1)).collect();
    assert_eq!(
        days,
        [
            ("1".to_owned(), "2026-12-10".to_owned()),
            ("2".to_owned(), "2026-12-12".to_owned()),
        ]
    );
    let view = bench.connection();
    assert_eq!(view.last_error, None);
    assert_eq!(view.synced_to, Some(date(2026, 12, 15)));

    bench.clock.advance(Duration::days(1));
    assert_eq!(
        bench
            .sync(&[corrected, row(3, "2026-12-16", "7.00")])
            .inserted,
        1
    );
}

/// Another amount or currency means one of the two answers is wrong about
/// money, so nothing of it is kept. The user learns which day to look at.
#[test]
fn a_changed_amount_or_currency_is_refused_and_names_the_day() {
    let mut bench = Bench::connected();
    bench.sync(&[row(1, "2026-12-10", "100.00")]);
    let before = stored(&bench);
    for changed in [
        row(1, "2026-12-10", "100.01"),
        row(1, "2026-12-10", "100.00").text(14, "EUR"),
    ] {
        let err = bench
            .try_sync(&[row(2, "2026-12-12", "5.00"), changed])
            .expect_err("the bank contradicts itself");
        assert_eq!(stored(&bench), before, "nothing of the answer is kept");
        assert_eq!(err.code(), "bank_movement_changed");
        assert!(err.to_string().contains("2026-12-10"), "{err}");
        assert_eq!(
            bench.connection().last_error.as_deref(),
            Some("bank_movement_changed")
        );
    }
}

/// Two accounts may hold movements with the same ID.
#[test]
fn movement_ids_belong_to_an_account() {
    let mut bench = Bench::connected();
    bench.sync(&[row(1, "2026-12-10", "100.00")]);
    let second = bench.add_account(other_account());
    bench.connect_account(second);
    bench.account = second;
    bench.bank.push_ok(answer_for(
        OTHER_ACCOUNT,
        OTHER_IBAN,
        "CZK",
        &[row(1, "2026-12-11", "7.00")],
    ));
    assert_eq!(bench.sync_now().expect("sync").inserted, 1);
    assert_eq!(bench.count("bank_movements"), 2);
}

// --- AC-15: audit --------------------------------------------------------------------------

#[test]
fn every_request_is_audited_with_counts_and_codes_only() {
    let mut bench = Bench::connected();
    bench.sync(&[row(1, "2026-12-10", "4321.00")
        .vs("77665544")
        .text(10, "Pavel Demo")]);
    bench.clock.advance(Duration::minutes(1));
    bench.bank.push_status(500, "");
    bench.sync_now().expect_err("refused");

    let requests = bench.account_audit("bank_request");
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].diff["from"], "2026-09-18");
    assert_eq!(requests[0].diff["to"], "2026-12-15");
    assert!(requests[0].diff["purpose"].is_string());
    let done = bench.account_audit("bank_sync");
    assert_eq!(done.len(), 1);
    assert_eq!(
        done[0].diff,
        serde_json::json!({
            "received": 1, "inserted": 1, "from": "2026-09-18", "to": "2026-12-15"
        })
    );
    let failed = bench.account_audit("bank_request_failed");
    assert_eq!(failed.len(), 1);
    assert_eq!(
        failed[0].diff,
        serde_json::json!({ "code": "bank_token_rejected" })
    );

    for entry in bench.audit("bank_account", bench.account) {
        let text = entry.diff.to_string();
        for private in ["FakeToken", "Pavel", "77665544", "4321", "432100"] {
            assert!(!text.contains(private), "{private} in {text}");
        }
    }
}

#[test]
fn configuration_changes_are_audited() {
    let mut bench = Bench::unconnected();
    let account = bench.account;
    let mut entries = bench.audit("bank_account", account).len();
    let mut expect_one_more = |bench: &Bench, what: &str| {
        let now = bench.audit("bank_account", account);
        assert_eq!(now.len(), entries + 1, "{what}");
        assert_eq!(now.last().map(|e| e.actor), Some(Actor::Cli), "{what}");
        entries = now.len();
    };
    bank::set_provider(
        &mut bench.db,
        Actor::Cli,
        account,
        BankProvider::Fio,
        &*bench.secrets,
    )
    .expect("provider");
    expect_one_more(&bench, "set_provider");
    bank::save_token(&mut bench.db, Actor::Cli, account, TOKEN, &*bench.secrets).expect("save");
    expect_one_more(&bench, "save_token");
    bank::remove_token(&mut bench.db, Actor::Cli, account, &*bench.secrets).expect("remove");
    expect_one_more(&bench, "remove_token");
}

// --- AC-17: the token stays in the keychain ---------------------------------------------------

#[test]
fn the_token_is_in_no_file_view_or_error() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("data").join("splatno.db");
    let mut bench = Bench::connected_at(&path);
    let mut texts = Vec::new();

    bench.bank.push_status(500, format!("bad token {TOKEN}"));
    let refused = bench.sync_now().expect_err("refused");
    bench.sync(&[row(1, "2026-12-10", "100.00")]);
    let too_soon = bench.sync_now().expect_err("too soon");
    bench.clock.advance(Duration::minutes(1));
    bench.bank.push_ok(format!("<html>{TOKEN}</html>"));
    let unreadable = bench.sync_now().expect_err("unreadable");
    let invalid = bank::save_token(
        &mut bench.db,
        Actor::Gui,
        bench.account,
        &format!("{TOKEN}X"),
        &*bench.secrets,
    )
    .expect_err("too long");
    for error in [refused, too_soon, unreadable, invalid] {
        texts.push(error.to_string());
        texts.push(format!("{error:?}"));
    }
    texts.push(serde_json::to_string(&bench.connection()).expect("json"));
    texts.push(serde_json::to_string(&bench.overview()).expect("json"));

    let out = dir.path().join("out");
    std::fs::create_dir(&out).expect("folder");
    export::export_all(&mut bench.db, Actor::Gui, &out, noon()).expect("export");
    splatno_core::backup::create_snapshot(&bench.db, &out, noon()).expect("backup");

    for text in texts {
        assert!(!text.contains("FakeToken"), "{text}");
        assert!(!text.contains("fioapi"), "{text}");
    }
    // The database is still open, so its WAL is searched too.
    let wal = dir.path().join("data").join("splatno.db-wal");
    assert!(wal.exists(), "the test must see the WAL");
    assert_eq!(
        files_containing(dir.path(), "FakeToken"),
        Vec::<std::path::PathBuf>::new()
    );
    assert!(bench.connection().token_set);
    drop(bench);
}

// --- AC-18: token input -------------------------------------------------------------------------

#[test]
fn a_malformed_token_never_reaches_the_keychain() {
    let mut bench = Bench::unconnected();
    bank::set_provider(
        &mut bench.db,
        Actor::Gui,
        bench.account,
        BankProvider::Fio,
        &UntouchableSecretStore,
    )
    .expect("choose Fio");
    let long = format!("{TOKEN}F");
    for (raw, code) in [
        ("", IssueCode::Required),
        (" \n", IssueCode::Required),
        ("FakeToken", IssueCode::InvalidFormat),
        (long.as_str(), IssueCode::InvalidFormat),
    ] {
        let err = bank::save_token(
            &mut bench.db,
            Actor::Gui,
            bench.account,
            raw,
            &UntouchableSecretStore,
        )
        .expect_err("malformed");
        assert_eq!(err.code(), "validation_failed");
        assert_eq!(err.issues().len(), 1);
        assert_eq!(
            (err.issues()[0].code, err.issues()[0].field),
            (code, "bank.token")
        );
        assert!(!err.to_string().contains("FakeToken"), "{err}");
    }
    assert!(!bench.connection().token_set);
}

#[test]
fn a_saved_token_is_trimmed_and_filed_under_the_iban() {
    let mut bench = Bench::unconnected();
    bank::set_provider(
        &mut bench.db,
        Actor::Gui,
        bench.account,
        BankProvider::Fio,
        &*bench.secrets,
    )
    .expect("choose Fio");
    assert!(!bench.connection().token_set);
    let pasted = format!("  {TOKEN}\r\n");
    bank::save_token(
        &mut bench.db,
        Actor::Gui,
        bench.account,
        &pasted,
        &*bench.secrets,
    )
    .expect("save");
    let stored = bench.secrets.get(TOKEN_KEY).expect("get").expect("stored");
    assert_eq!(stored.expose(), TOKEN);
    let view = bench.connection();
    assert!(view.token_set);
    assert_eq!(view.provider, BankProvider::Fio);
}

/// Saving is two steps, the keychain and the database. If the second fails,
/// the first must not leave a token that Settings denies.
#[test]
fn a_failed_save_leaves_no_token_behind() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("splatno.db");
    let mut bench = Bench::connected_at(&path);
    bank::remove_token(&mut bench.db, Actor::Gui, bench.account, &*bench.secrets).expect("remove");
    bench
        .db
        .conn()
        .busy_timeout(std::time::Duration::ZERO)
        .expect("do not wait for the lock");
    let other = Database::open(&path).expect("open second connection");
    other
        .conn()
        .execute_batch("BEGIN IMMEDIATE")
        .expect("hold the write lock");
    let err = bank::save_token(
        &mut bench.db,
        Actor::Gui,
        bench.account,
        TOKEN,
        &*bench.secrets,
    )
    .expect_err("the database is locked");
    assert_eq!(err.code(), "database_error", "the first cause is reported");
    other.conn().execute_batch("ROLLBACK").expect("release");
    assert!(!bench.connection().token_set);
    assert_eq!(bench.secrets.get(TOKEN_KEY), Ok(None));
    drop((bench, other));
}

/// Replacing a token that works: if the database refuses, the old one stays
/// in both places. Settings would show the new one as verified otherwise.
#[test]
fn a_failed_replacement_keeps_the_old_token() {
    let mut bench = Bench::connected();
    bench.bank.push_ok(EMPTY);
    bench.verify_now().expect("verify");
    let before = bench.connection();
    bench
        .db
        .conn()
        .execute_batch(
            "CREATE TEMP TRIGGER refuse BEFORE UPDATE ON main.bank_connections
             BEGIN SELECT RAISE(ABORT, 'full disk'); END",
        )
        .expect("make every write fail");
    let account = bench.account;
    let secrets = Rc::clone(&bench.secrets);
    let err = bank::save_token(&mut bench.db, Actor::Gui, account, OTHER_TOKEN, &*secrets)
        .expect_err("not stored");
    assert_eq!(err.code(), "database_error");
    let old = BankToken::parse(TOKEN).expect("token");
    assert_eq!(secrets.get(TOKEN_KEY), Ok(Some(old)));
    assert_eq!(bench.connection(), before);
}

/// The keychain refuses to put the old token back. Then there must be none,
/// rather than a new one that Settings call verified.
#[test]
fn a_replacement_that_cannot_be_undone_leaves_no_token() {
    struct OneWrite<'a>(&'a dyn SecretStore, std::cell::Cell<bool>);
    impl SecretStore for OneWrite<'_> {
        fn get(&self, key: &str) -> Result<Option<BankToken>, SecretError> {
            self.0.get(key)
        }
        fn set(&self, key: &str, token: &BankToken) -> Result<(), SecretError> {
            if self.1.replace(true) {
                return Err(SecretError::Locked);
            }
            self.0.set(key, token)
        }
        fn delete(&self, key: &str) -> Result<(), SecretError> {
            self.0.delete(key)
        }
    }
    let mut bench = Bench::connected();
    bench
        .db
        .conn()
        .execute_batch(
            "CREATE TEMP TRIGGER refuse BEFORE UPDATE ON main.bank_connections
             BEGIN SELECT RAISE(ABORT, 'full disk'); END",
        )
        .expect("make every write fail");
    let secrets = Rc::clone(&bench.secrets);
    let store = OneWrite(&*secrets, std::cell::Cell::new(false));
    let account = bench.account;
    let err = bank::save_token(&mut bench.db, Actor::Gui, account, OTHER_TOKEN, &store)
        .expect_err("not stored");
    assert_eq!(err.code(), "database_error", "the first cause is reported");
    assert_eq!(secrets.get(TOKEN_KEY), Ok(None));
}

/// A database restored from before the connection knows nothing of the token
/// that is still in the keychain. What Settings do not show is not used.
#[test]
fn a_token_the_settings_do_not_show_is_not_used() {
    let mut bench = Bench::connected();
    bench
        .db
        .conn()
        .execute("DELETE FROM bank_connections", [])
        .expect("an older database");
    bank::set_provider(
        &mut bench.db,
        Actor::Gui,
        bench.account,
        BankProvider::Fio,
        &*bench.secrets,
    )
    .expect("choose Fio");
    assert!(!bench.connection().token_set);
    let result = bench.try_sync(&[]);
    assert_eq!(bench.bank.calls(), 0, "the hidden token was sent");
    assert_eq!(result.expect_err("no token").code(), "bank_token_missing");
}

// --- AC-19: removal -------------------------------------------------------------------------------

#[test]
fn removing_the_token_or_leaving_fio_deletes_the_entry() {
    let mut bench = Bench::connected();
    bank::remove_token(&mut bench.db, Actor::Gui, bench.account, &*bench.secrets).expect("remove");
    assert_eq!(bench.secrets.get(TOKEN_KEY), Ok(None));
    let view = bench.connection();
    assert_eq!((view.provider, view.token_set), (BankProvider::Fio, false));
    assert_eq!(
        bench.sync_now().expect_err("no token").code(),
        "bank_token_missing"
    );

    for provider in [BankProvider::None, BankProvider::Other] {
        let mut bench = Bench::connected();
        bench.sync(&[row(1, "2026-12-10", "100.00")]);
        bank::set_provider(
            &mut bench.db,
            Actor::Gui,
            bench.account,
            provider,
            &*bench.secrets,
        )
        .expect("leave Fio");
        assert_eq!(bench.secrets.get(TOKEN_KEY), Ok(None));
        let view = bench.connection();
        assert_eq!((view.provider, view.token_set), (provider, false));
        assert_eq!(bench.count("bank_movements"), 1, "movements stay");
        bench.clock.advance(Duration::minutes(1));
        assert_eq!(
            bench.sync_now().expect_err("disconnected").code(),
            "bank_not_connected"
        );
    }
}

/// A demo database has an account with the same row id. Its token is another
/// entry.
#[test]
fn removal_in_another_database_keeps_this_token() {
    let mut bench = Bench::connected();
    let mut demo = Database::open_in_memory().expect("open");
    service::profile::save_profile(&mut demo, Actor::Gui, demo_profile()).expect("profile");
    let id = service::profile::add_bank_account(&mut demo, Actor::Gui, other_account())
        .expect("account");
    assert_eq!(id, bench.account, "the row ids must collide for this test");
    let secrets = Rc::clone(&bench.secrets);
    bank::set_provider(&mut demo, Actor::Gui, id, BankProvider::Fio, &*secrets).expect("fio");
    bank::save_token(&mut demo, Actor::Gui, id, OTHER_TOKEN, &*secrets).expect("save");
    bank::remove_token(&mut demo, Actor::Gui, id, &*secrets).expect("remove");
    let kept = secrets.get(TOKEN_KEY).expect("get").expect("kept");
    assert_eq!(kept.expose(), TOKEN);
    bench.sync(&[]);
}

/// One account number in two currencies is two accounts with two tokens.
#[test]
fn currencies_of_one_account_have_their_own_tokens() {
    let mut bench = Bench::connected();
    let euro = bench.add_account(NewBankAccount {
        currency: Currency::Eur,
        ..demo_account()
    });
    bank::set_provider(
        &mut bench.db,
        Actor::Gui,
        euro,
        BankProvider::Fio,
        &*bench.secrets,
    )
    .expect("fio");
    bank::save_token(
        &mut bench.db,
        Actor::Gui,
        euro,
        OTHER_TOKEN,
        &*bench.secrets,
    )
    .expect("save");
    bank::remove_token(&mut bench.db, Actor::Gui, euro, &*bench.secrets).expect("remove");
    assert!(bench.connection().token_set);
    let kept = bench.secrets.get(TOKEN_KEY).expect("get").expect("kept");
    assert_eq!(kept.expose(), TOKEN);
}

// --- AC-20: no keychain ------------------------------------------------------------------------------

#[test]
fn a_failing_keychain_has_its_code_and_costs_no_request() {
    for (failure, code) in [
        (SecretError::Unavailable, "keychain_unavailable"),
        (SecretError::Locked, "keychain_locked"),
    ] {
        let mut bench = Bench::connected();
        let broken = BrokenSecretStore(failure);
        let clock = Rc::clone(&bench.clock);
        let now = || clock.now();
        let err = bank::sync(
            &mut bench.db,
            Actor::Gui,
            bench.account,
            &broken,
            &bench.bank,
            &now,
        )
        .expect_err("no keychain");
        assert_eq!(err.code(), code);
        let err = bank::verify(
            &mut bench.db,
            Actor::Gui,
            bench.account,
            &broken,
            &bench.bank,
            &now,
        )
        .expect_err("no keychain");
        assert_eq!(err.code(), code);
        assert_eq!(bench.bank.calls(), 0);
        assert!(bench.connection().token_set, "the token may still be there");
        // Nothing was sent, so the next attempt need not wait.
        bench.bank.push_ok(EMPTY);
        bench.sync_now().expect("sync at the same moment");
    }
}

#[test]
fn a_failing_keychain_changes_no_setting() {
    let mut bench = Bench::connected();
    let broken = BrokenSecretStore(SecretError::Locked);
    let account = bench.account;
    let before = bench.connection();
    let left = bank::set_provider(
        &mut bench.db,
        Actor::Gui,
        account,
        BankProvider::None,
        &broken,
    );
    let removed = bank::remove_token(&mut bench.db, Actor::Gui, account, &broken);
    let saved = bank::save_token(&mut bench.db, Actor::Gui, account, OTHER_TOKEN, &broken);
    for result in [left.map(drop), removed.map(drop), saved] {
        assert_eq!(result.expect_err("locked").code(), "keychain_locked");
    }
    assert_eq!(bench.connection(), before);

    // A token that could not be stored is not reported as stored.
    let mut bench = Bench::unconnected();
    let account = bench.account;
    bank::set_provider(
        &mut bench.db,
        Actor::Gui,
        account,
        BankProvider::Fio,
        &broken,
    )
    .expect("needs no keychain");
    bank::save_token(&mut bench.db, Actor::Gui, account, TOKEN, &broken).expect_err("locked");
    assert!(!bench.connection().token_set);
}

/// A backup restored on a computer without a password store: the account can
/// be disconnected, and the caller learns that a token may be left behind.
#[test]
fn an_account_can_be_disconnected_without_a_keychain() {
    let absent = BrokenSecretStore(SecretError::Unavailable);
    for provider in [BankProvider::None, BankProvider::Other] {
        let mut bench = Bench::connected();
        let account = bench.account;
        let done = bank::set_provider(&mut bench.db, Actor::Gui, account, provider, &absent)
            .expect("no keychain must not keep the account on Fio");
        assert!(done.token_may_remain);
        let view = bench.connection();
        assert_eq!(view.provider, provider);
        assert!(!view.token_set);
        let audit = bench.audit("bank_account", account);
        assert_eq!(
            audit.last().map(|e| e.action.as_str()),
            Some("set_provider")
        );
    }

    let mut bench = Bench::connected();
    let account = bench.account;
    let done = bank::remove_token(&mut bench.db, Actor::Gui, account, &absent)
        .expect("no keychain must not keep the token recorded");
    assert!(done.token_may_remain);
    assert!(!bench.connection().token_set);

    // A working keychain leaves nothing behind.
    let mut bench = Bench::connected();
    let account = bench.account;
    let done =
        bank::remove_token(&mut bench.db, Actor::Gui, account, &*bench.secrets).expect("remove");
    assert!(!done.token_may_remain);
}

/// A database restored on another computer says "token saved", but that
/// computer's keychain is empty.
#[test]
fn a_missing_token_is_reported_and_no_longer_shown_as_saved() {
    let mut bench = Bench::connected();
    let empty = MemorySecretStore::new();
    let clock = Rc::clone(&bench.clock);
    let err = bank::sync(
        &mut bench.db,
        Actor::Gui,
        bench.account,
        &empty,
        &bench.bank,
        &|| clock.now(),
    )
    .expect_err("missing");
    assert!(matches!(err, Error::Bank(BankError::TokenMissing)));
    assert_eq!(bench.bank.calls(), 0);
    let view = bench.connection();
    assert!(!view.token_set);
    assert_eq!(view.last_error.as_deref(), Some("bank_token_missing"));
    // The 30 seconds were not used up.
    bank::save_token(
        &mut bench.db,
        Actor::Gui,
        bench.account,
        TOKEN,
        &*bench.secrets,
    )
    .expect("enter it again");
    bench.bank.push_ok(EMPTY);
    bench.sync_now().expect("sync at the same moment");
}

// --- Choosing a provider ----------------------------------------------------------------------------------

#[test]
fn providers_that_cannot_work_are_refused() {
    let mut bench = Bench::unconnected();
    let account = bench.account;
    let secrets = Rc::clone(&bench.secrets);
    let moneta = bank::set_provider(
        &mut bench.db,
        Actor::Gui,
        account,
        BankProvider::Moneta,
        &*secrets,
    )
    .expect_err("not available yet");
    assert_eq!(moneta.code(), "bank_provider_unavailable");

    // Fio's API serves Fio's own accounts (bank code 2010).
    let elsewhere = bench.add_account(NewBankAccount {
        bank_code: "9999".into(),
        ..other_account()
    });
    let wrong = bank::set_provider(
        &mut bench.db,
        Actor::Gui,
        elsewhere,
        BankProvider::Fio,
        &*secrets,
    )
    .expect_err("another bank");
    assert_eq!(wrong.code(), "bank_provider_wrong_bank");
    bank::set_provider(
        &mut bench.db,
        Actor::Gui,
        elsewhere,
        BankProvider::Other,
        &*secrets,
    )
    .expect("any bank can be \"other\"");

    let missing = bank::set_provider(&mut bench.db, Actor::Gui, 999, BankProvider::Fio, &*secrets)
        .expect_err("no such account");
    assert_eq!(missing.code(), "not_found");
    let unconnected = bank::save_token(&mut bench.db, Actor::Gui, account, TOKEN, &*secrets)
        .expect_err("no provider chosen");
    assert_eq!(unconnected.code(), "bank_not_connected");
    assert_eq!(secrets.get(TOKEN_KEY), Ok(None));
    assert_eq!(bench.connection().provider, BankProvider::None);
}

/// The same account entered twice would share a token and store every
/// payment twice.
#[test]
fn an_account_is_connected_only_once() {
    let mut bench = Bench::connected();
    let twin = bench.add_account(NewBankAccount {
        is_default: false,
        ..demo_account()
    });
    let secrets = Rc::clone(&bench.secrets);
    let err = bank::set_provider(
        &mut bench.db,
        Actor::Gui,
        twin,
        BankProvider::Fio,
        &*secrets,
    )
    .and_then(|_| bank::save_token(&mut bench.db, Actor::Gui, twin, TOKEN, &*secrets))
    .expect_err("already connected");
    assert_eq!(err.code(), "bank_account_duplicate");
}

// --- sync_due ----------------------------------------------------------------------------------------------

#[test]
fn sync_due_touches_nothing_without_a_connected_account() {
    let mut bench = Bench::unconnected();
    let runs = bank::sync_due(
        &mut bench.db,
        Actor::Cli,
        &UntouchableSecretStore,
        &bench.bank,
        &noon,
    )
    .expect("nothing to do");
    assert!(runs.is_empty());
    // Connected, but the token was never entered.
    bank::set_provider(
        &mut bench.db,
        Actor::Cli,
        bench.account,
        BankProvider::Fio,
        &UntouchableSecretStore,
    )
    .expect("choose Fio");
    let runs = bank::sync_due(
        &mut bench.db,
        Actor::Cli,
        &UntouchableSecretStore,
        &bench.bank,
        &noon,
    )
    .expect("nothing to do");
    assert!(runs.is_empty());
}

#[test]
fn sync_due_runs_at_most_once_an_hour() {
    let mut bench = Bench::connected();
    let clock = Rc::clone(&bench.clock);
    let now = || -> DateTime<Utc> { clock.now() };
    let run = |bench: &mut Bench| {
        bank::sync_due(
            &mut bench.db,
            Actor::Cli,
            &*bench.secrets,
            &bench.bank,
            &now,
        )
        .expect("sync_due")
        .len()
    };
    bench.bank.push_ok(EMPTY);
    assert_eq!(run(&mut bench), 1);
    bench.clock.advance(Duration::minutes(59));
    assert_eq!(run(&mut bench), 0);
    bench.clock.advance(Duration::minutes(2));
    bench.bank.push_ok(EMPTY);
    assert_eq!(run(&mut bench), 1);
    assert_eq!(bench.bank.calls(), 2);
}

#[test]
fn sync_due_goes_on_after_a_failed_account() {
    let mut bench = Bench::connected();
    let second = bench.add_account(other_account());
    bench.connect_account(second);
    bench.bank.push_status(500, "");
    bench.bank.push_ok(answer_for(
        OTHER_ACCOUNT,
        OTHER_IBAN,
        "CZK",
        &[row(1, "2026-12-10", "100.00")],
    ));
    let runs = bank::sync_due(
        &mut bench.db,
        Actor::Cli,
        &*bench.secrets,
        &bench.bank,
        &noon,
    )
    .expect("sync_due");
    let outcome: Vec<_> = runs
        .iter()
        .map(|run| {
            let result = run.result.as_ref();
            (
                run.bank_account_id,
                run.label.as_str(),
                result.map(|r| r.inserted).map_err(Error::code),
            )
        })
        .collect();
    assert_eq!(
        outcome,
        [
            (bench.account, "Main", Err("bank_token_rejected")),
            (second, "Second", Ok(1)),
        ]
    );
}

// --- AC-21, AC-22: rights --------------------------------------------------------------------------------------

#[test]
fn ai_clients_are_refused_everywhere() {
    let mut bench = Bench::unconnected();
    let audit_before = bench.count("audit_log");
    let (db, account, bank_api) = (&mut bench.db, bench.account, &bench.bank);
    let secrets = &UntouchableSecretStore;
    let mcp = Actor::Mcp;
    let nobody = Uuid::nil();
    let any_gap = DateGap {
        from: date(2026, 12, 15),
        to: date(2027, 2, 14),
    };
    let results = [
        bank::set_provider(db, mcp, account, BankProvider::Fio, secrets).map(drop),
        bank::save_token(db, mcp, account, TOKEN, secrets),
        bank::remove_token(db, mcp, account, secrets).map(drop),
        bank::verify(db, mcp, account, secrets, bank_api, &noon),
        bank::sync(db, mcp, account, secrets, bank_api, &noon).map(drop),
        bank::sync_due(db, mcp, secrets, bank_api, &noon).map(drop),
        bank::clear_gap(db, mcp, account, any_gap),
        bank::connections(db, mcp).map(drop),
        bank::overview(db, mcp).map(drop),
        bank::invoice_payments(db, mcp, nobody).map(drop),
        bank::assignable_invoices(db, mcp, 1).map(drop),
        bank::confirm_payment(db, mcp, 1, nobody, &unseen(MatchKind::Exact), any_gap.to),
        bank::reject_match(db, mcp, 1, nobody),
        bank::set_dismissed(db, mcp, &[1], true),
    ];
    for (index, result) in results.into_iter().enumerate() {
        assert_eq!(
            result.expect_err("refused").code(),
            "gui_only",
            "function {index}"
        );
    }
    assert_eq!(bench.count("audit_log"), audit_before);
}

#[test]
fn the_cli_may_configure_and_sync() {
    let mut bench = Bench::unconnected();
    let (db, account, cli) = (&mut bench.db, bench.account, Actor::Cli);
    let secrets = &*bench.secrets;
    bank::set_provider(db, cli, account, BankProvider::Fio, secrets).expect("provider");
    bank::save_token(db, cli, account, TOKEN, secrets).expect("token");
    bench.bank.push_ok(EMPTY);
    bank::verify(db, cli, account, secrets, &bench.bank, &noon).expect("verify");
    let later = || noon() + Duration::minutes(1);
    bench.bank.push_ok(EMPTY);
    bank::sync(db, cli, account, secrets, &bench.bank, &later).expect("sync");
    assert_eq!(bank::connections(db, cli).expect("connections").len(), 1);
    assert!(bank::overview(db, cli).expect("overview").connected);
    bank::remove_token(db, cli, account, secrets).expect("remove");
    let audit = bench.audit("bank_account", account);
    assert_eq!(audit.last().map(|e| e.actor), Some(Actor::Cli));
}

/// The token type itself gives no way to print or serialise the secret; this
/// pins what the front ends see instead.
#[test]
fn a_connection_view_has_no_token_field() {
    let mut bench = Bench::connected();
    let view = serde_json::to_value(bench.connection()).expect("json");
    let object = view.as_object().expect("object");
    assert_eq!(object["token_set"], true);
    assert!(
        object
            .keys()
            .all(|key| key == "token_set" || !key.contains("token")),
        "{object:?}"
    );
    assert!(BankToken::parse(TOKEN).is_ok());
}
