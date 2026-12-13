//! Czech public holidays and working days.
//!
//! Public holidays (státní svátky and ostatní svátky) per § 1 and § 2 of act
//! 245/2000 Sb.: 1 January, Good Friday, Easter Monday, 1 May, 8 May, 5 July,
//! 6 July, 28 September, 28 October, 17 November and 24 to 26 December.
//!
//! Used to shift deadlines: a deadline of the tax administration that falls on
//! a Saturday, Sunday or public holiday moves to the next working day (§ 33
//! odst. 4 of the tax procedure code 280/2009 Sb.).

use chrono::{Datelike, NaiveDate, Weekday};

/// Easter Sunday of `year` in the Gregorian calendar, by the anonymous
/// Gregorian algorithm (Meeus/Jones/Butcher). `None` only for a year chrono
/// cannot represent.
pub fn easter_sunday(year: i32) -> Option<NaiveDate> {
    let a = year.rem_euclid(19);
    let b = year.div_euclid(100);
    let c = year.rem_euclid(100);
    let d = b / 4;
    let e = b % 4;
    let f = (b + 8) / 25;
    let g = (b - f + 1) / 3;
    let h = (19 * a + b - d - g + 15).rem_euclid(30);
    let i = c / 4;
    let k = c % 4;
    let l = (32 + 2 * e + 2 * i - h - k).rem_euclid(7);
    let m = (a + 11 * h + 22 * l) / 451;
    let month = (h + l - 7 * m + 114) / 31;
    let day = (h + l - 7 * m + 114) % 31 + 1;
    NaiveDate::from_ymd_opt(year, u32::try_from(month).ok()?, u32::try_from(day).ok()?)
}

/// Fixed-date holidays as (month, day), act 245/2000 Sb.
const FIXED_HOLIDAYS: [(u32, u32); 11] = [
    (1, 1),
    (5, 1),
    (5, 8),
    (7, 5),
    (7, 6),
    (9, 28),
    (10, 28),
    (11, 17),
    (12, 24),
    (12, 25),
    (12, 26),
];

/// Whether `date` is a Czech public holiday.
pub fn is_public_holiday(date: NaiveDate) -> bool {
    if FIXED_HOLIDAYS.contains(&(date.month(), date.day())) {
        return true;
    }
    match easter_sunday(date.year()) {
        Some(easter) => {
            let good_friday = easter.pred_opt().and_then(|d| d.pred_opt());
            let easter_monday = easter.succ_opt();
            Some(date) == good_friday || Some(date) == easter_monday
        }
        None => false,
    }
}

/// Whether `date` is a working day: not a weekend and not a public holiday.
pub fn is_working_day(date: NaiveDate) -> bool {
    !matches!(date.weekday(), Weekday::Sat | Weekday::Sun) && !is_public_holiday(date)
}

/// `date` itself if it is a working day, otherwise the next working day
/// (§ 33 odst. 4 of act 280/2009 Sb.).
pub fn next_working_day(date: NaiveDate) -> NaiveDate {
    let mut day = date;
    // Never more than a few days apart (the longest run is 24-26 December
    // plus a weekend); the bound only guards against the end of chrono's range.
    for _ in 0..14 {
        if is_working_day(day) {
            return day;
        }
        match day.succ_opt() {
            Some(next) => day = next,
            None => return day,
        }
    }
    day
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).expect("valid date")
    }

    #[test]
    fn easter_dates() {
        assert_eq!(easter_sunday(2024), Some(date(2024, 3, 31)));
        assert_eq!(easter_sunday(2025), Some(date(2025, 4, 20)));
        assert_eq!(easter_sunday(2026), Some(date(2026, 4, 5)));
        assert_eq!(easter_sunday(2027), Some(date(2027, 3, 28)));
    }

    #[test]
    fn movable_and_fixed_holidays() {
        assert!(is_public_holiday(date(2027, 3, 26))); // Good Friday
        assert!(is_public_holiday(date(2027, 3, 29))); // Easter Monday
        assert!(!is_public_holiday(date(2027, 3, 28))); // Easter Sunday itself is a Sunday, not listed
        assert!(is_public_holiday(date(2026, 4, 3)));
        assert!(is_public_holiday(date(2026, 4, 6)));
        assert!(is_public_holiday(date(2027, 5, 8)));
        assert!(is_public_holiday(date(2027, 12, 24)));
        assert!(!is_public_holiday(date(2027, 5, 10)));
    }

    #[test]
    fn shifts_to_next_working_day() {
        // 1 May 2027 is a Saturday and a holiday -> Monday 3 May.
        assert_eq!(next_working_day(date(2027, 5, 1)), date(2027, 5, 3));
        // 8 May 2027 is a Saturday and a holiday -> Monday 10 May.
        assert_eq!(next_working_day(date(2027, 5, 8)), date(2027, 5, 10));
        // 10 January 2027 is a Sunday -> Monday 11 January.
        assert_eq!(next_working_day(date(2027, 1, 10)), date(2027, 1, 11));
        // 25 December 2026 (Friday) -> 26 Saturday, 27 Sunday -> Monday 28.
        assert_eq!(next_working_day(date(2026, 12, 25)), date(2026, 12, 28));
        // A working day stays.
        assert_eq!(next_working_day(date(2027, 6, 3)), date(2027, 6, 3));
    }
}
