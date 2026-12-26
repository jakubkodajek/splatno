//! Calendar days in Prague. The bank books by the local day, while clocks
//! and its epoch dates are in UTC.
//!
//! Prague is UTC+1, and UTC+2 from the last Sunday of March 01:00 UTC to the
//! last Sunday of October 01:00 UTC (Directive 2000/84/EC, art. 2 and 3,
//! <https://eur-lex.europa.eu/eli/dir/2000/84/oj>). The rule is written out
//! here so the core needs no time zone database.

use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, Utc};

/// Years [`prague_date`] accepts. Anything else is a wrong unit (seconds
/// instead of milliseconds) or damaged data, not a booking day.
const YEARS: std::ops::RangeInclusive<i32> = 2000..=2100;

/// The day in Prague at `at`.
pub fn prague_day(at: DateTime<Utc>) -> NaiveDate {
    let hours = if is_summer_time(at.naive_utc()) { 2 } else { 1 };
    (at.naive_utc() + Duration::hours(hours)).date()
}

/// The day in Prague at `epoch_ms` (milliseconds since 1970), or `None`
/// outside the years 2000 to 2100.
pub fn prague_date(epoch_ms: i64) -> Option<NaiveDate> {
    let at = DateTime::from_timestamp_millis(epoch_ms)?;
    // Checked first: adding hours at the very end of chrono's range panics.
    if !(YEARS.start() - 1..=YEARS.end() + 1).contains(&at.year()) {
        return None;
    }
    let day = prague_day(at);
    YEARS.contains(&day.year()).then_some(day)
}

fn is_summer_time(utc: NaiveDateTime) -> bool {
    match (clock_change(utc.year(), 3), clock_change(utc.year(), 10)) {
        (Some(start), Some(end)) => (start..end).contains(&utc),
        _ => false,
    }
}

/// 01:00 UTC on the last Sunday of a month with 31 days (March, October).
fn clock_change(year: i32, month: u32) -> Option<NaiveDateTime> {
    let last = NaiveDate::from_ymd_opt(year, month, 31)?;
    let sunday = last - Duration::days(last.weekday().num_days_from_sunday().into());
    Some(sunday.and_time(NaiveTime::from_hms_opt(1, 0, 0)?))
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;

    fn day(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).expect("valid date")
    }

    fn at(y: i32, m: u32, d: u32, h: u32, min: u32, s: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(y, m, d, h, min, s)
            .single()
            .expect("valid time")
    }

    #[test]
    fn clocks_change_on_the_last_sundays() {
        for (year, march, october) in [(2024, 31, 27), (2026, 29, 25), (2027, 28, 31)] {
            let start = at(year, 3, march, 1, 0, 0).naive_utc();
            let end = at(year, 10, october, 1, 0, 0).naive_utc();
            let second = Duration::seconds(1);
            assert!(!is_summer_time(start - second), "{year}");
            assert!(is_summer_time(start), "{year}");
            assert!(is_summer_time(end - second), "{year}");
            assert!(!is_summer_time(end), "{year}");
        }
    }

    #[test]
    fn midnight_is_an_hour_earlier_in_summer() {
        assert_eq!(prague_day(at(2026, 1, 9, 22, 59, 59)), day(2026, 1, 9));
        assert_eq!(prague_day(at(2026, 1, 9, 23, 0, 0)), day(2026, 1, 10));
        assert_eq!(prague_day(at(2026, 7, 9, 21, 59, 59)), day(2026, 7, 9));
        assert_eq!(prague_day(at(2026, 7, 9, 22, 0, 0)), day(2026, 7, 10));
    }

    #[test]
    fn only_plausible_years_are_dates() {
        // The document's example value.
        assert_eq!(prague_date(1_340_661_600_000), Some(day(2012, 6, 26)));
        let first = at(1999, 12, 31, 23, 0, 0).timestamp_millis();
        assert_eq!(prague_date(first), Some(day(2000, 1, 1)));
        assert_eq!(prague_date(first - 1), None);
        let end = at(2100, 12, 31, 23, 0, 0).timestamp_millis();
        assert_eq!(prague_date(end - 1), Some(day(2100, 12, 31)));
        for ms in [end, 0, -1, i64::MIN, i64::MAX] {
            assert_eq!(prague_date(ms), None, "{ms}");
        }
    }
}
