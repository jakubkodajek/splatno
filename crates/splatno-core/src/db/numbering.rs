//! Number allocation.
//!
//! Must be called inside the issue transaction: the counter only moves when
//! the whole issue commits, so a failure rolls the number back and the series
//! stays gap-free.

use rusqlite::{Connection, OptionalExtension, params};

use crate::domain::numbering::NumberPattern;
use crate::error::{Error, Issue, IssueCode, Result};

/// The next number in `series` for `year`. Starts the year's counter with
/// `profile_pattern` if this is the year's first number.
pub fn allocate(
    conn: &Connection,
    series: &str,
    year: i32,
    profile_pattern: &str,
) -> Result<String> {
    let existing: Option<(String, i64)> = conn
        .query_row(
            "SELECT pattern, next_value FROM number_sequences WHERE series = ?1 AND year = ?2",
            params![series, year],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;

    let (pattern_text, counter) = match existing {
        Some(found) => found,
        None => {
            conn.execute(
                "INSERT INTO number_sequences (series, year, pattern, next_value)
                 VALUES (?1, ?2, ?3, 1)",
                params![series, year, profile_pattern],
            )?;
            (profile_pattern.to_owned(), 1)
        }
    };

    let pattern = NumberPattern::parse(&pattern_text).map_err(|_| {
        Error::Validation(vec![Issue::new(
            IssueCode::InvalidFormat,
            "profile.number_pattern",
        )])
    })?;
    let number = u64::try_from(counter)
        .ok()
        .and_then(|counter| pattern.format(year, counter))
        .ok_or_else(|| {
            Error::Validation(vec![Issue::new(
                IssueCode::SequenceExhausted,
                "profile.number_pattern",
            )])
        })?;

    conn.execute(
        "UPDATE number_sequences SET next_value = next_value + 1 WHERE series = ?1 AND year = ?2",
        params![series, year],
    )?;
    Ok(number)
}
