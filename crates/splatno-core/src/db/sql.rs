//! Conversions between SQLite columns and domain types.
//!
//! Enums are TEXT, decimals are TEXT, UUIDs are TEXT, JSON is TEXT. These
//! helpers read a named column and turn parse failures into rusqlite errors.

use std::str::FromStr;

use chrono::{DateTime, Utc};
use rusqlite::Row;
use rusqlite::types::Type;
use rust_decimal::Decimal;
use serde::de::DeserializeOwned;
use uuid::Uuid;

fn conversion_error(column: &str, value: &str, error: impl std::fmt::Display) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(
        0,
        Type::Text,
        format!("column {column}: cannot parse {value:?}: {error}").into(),
    )
}

/// Reads a TEXT column and parses it with `FromStr` (enums, decimals, UUIDs).
pub fn parse<T>(row: &Row<'_>, column: &str) -> rusqlite::Result<T>
where
    T: FromStr,
    T::Err: std::fmt::Display,
{
    let raw: String = row.get(column)?;
    raw.parse().map_err(|e| conversion_error(column, &raw, e))
}

/// Like [`parse`] for a nullable column.
pub fn parse_opt<T>(row: &Row<'_>, column: &str) -> rusqlite::Result<Option<T>>
where
    T: FromStr,
    T::Err: std::fmt::Display,
{
    let raw: Option<String> = row.get(column)?;
    raw.map(|raw| raw.parse().map_err(|e| conversion_error(column, &raw, e)))
        .transpose()
}

/// Reads a nullable TEXT column holding JSON.
pub fn json_opt<T: DeserializeOwned>(row: &Row<'_>, column: &str) -> rusqlite::Result<Option<T>> {
    let raw: Option<String> = row.get(column)?;
    raw.map(|raw| serde_json::from_str(&raw).map_err(|e| conversion_error(column, &raw, e)))
        .transpose()
}

/// Reads a non-null TEXT column holding JSON.
pub fn json<T: DeserializeOwned>(row: &Row<'_>, column: &str) -> rusqlite::Result<T> {
    let raw: String = row.get(column)?;
    serde_json::from_str(&raw).map_err(|e| conversion_error(column, &raw, e))
}

pub fn decimal(row: &Row<'_>, column: &str) -> rusqlite::Result<Decimal> {
    parse(row, column)
}

pub fn uuid(row: &Row<'_>, column: &str) -> rusqlite::Result<Uuid> {
    parse(row, column)
}

/// Current time in UTC, the only clock used for stored timestamps.
pub fn now() -> DateTime<Utc> {
    Utc::now()
}

/// Serializes a value for a JSON TEXT column.
pub fn to_json<T: serde::Serialize>(value: &T) -> crate::Result<String> {
    Ok(serde_json::to_string(value)?)
}
