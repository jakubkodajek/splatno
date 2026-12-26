//! Fio banka API (API Bankovnictví v1.9, 16.10.2025,
//! <https://www.fio.cz/docs/cz/API_Bankovnictvi.pdf>).
//!
//! Only `periods` is used. The bank's `last` cursor belongs to the token and
//! loses movements when two programs share it, so Splatno keeps its own.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::fmt;

use chrono::{Datelike, NaiveDate};
use rust_decimal::Decimal;
use serde::{Deserialize, Deserializer};
use serde_json::value::RawValue;

use super::{BankError, BankToken, Reply, Statement, TransportFailure};
use crate::domain::bank_movement::{BankProvider, NewMovement};
use crate::domain::prague_time::{YEARS, prague_date};
use crate::domain::text;
use crate::money::Amount;

#[cfg(feature = "fio-client")]
pub use super::http::HttpTransport;

/// Root of the API (ch. 5).
pub const BASE_URL: &str = "https://fioapi.fio.cz/v1/rest";

/// A request for the movements of one period. `Debug` hides the token.
#[derive(Clone, PartialEq, Eq)]
pub struct FioRequest {
    token: BankToken,
    from: NaiveDate,
    to: NaiveDate,
}

impl FioRequest {
    /// Movements booked from `from` to `to`, both days included.
    pub fn new(token: BankToken, from: NaiveDate, to: NaiveDate) -> Self {
        FioRequest { token, from, to }
    }

    /// The first and the last day asked for.
    pub fn window(&self) -> (NaiveDate, NaiveDate) {
        (self.from, self.to)
    }

    /// The address to call. It contains the token: only a [`super::Transport`]
    /// may use it, and never in an error or a log.
    pub fn url(&self) -> String {
        format!(
            "{BASE_URL}/periods/{}/{}/{}/transactions.json",
            self.token.expose(),
            self.from.format("%Y-%m-%d"),
            self.to.format("%Y-%m-%d"),
        )
    }
}

impl fmt::Debug for FioRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FioRequest")
            .field("token", &self.token)
            .field("from", &self.from)
            .field("to", &self.to)
            .finish()
    }
}

/// Longest symbol kept; a longer one is dropped. The document allows 10 digits (4 for the constant
/// symbol); the reserve is ours.
const MAX_SYMBOL_CHARS: usize = 20;
/// Longest counter-account number and name kept, as documented (columns 2
/// and 10).
const MAX_COUNTERPARTY_CHARS: usize = 255;
/// Longest bank code, own account number or IBAN kept. Our own limit.
const MAX_ACCOUNT_CHARS: usize = 64;
/// Longest number text read as an amount.
const MAX_NUMBER_CHARS: usize = 40;

/// Turns the outcome of a request into a statement or a stable error.
///
/// Status codes follow ch. 8 of the document. It does not describe the body
/// of a refusal, so that is never read.
pub fn read_reply(reply: Result<Reply, TransportFailure>) -> Result<Statement, BankError> {
    let reply = reply.map_err(|failure| match failure {
        TransportFailure::Unavailable => BankError::Unavailable,
        TransportFailure::TooLarge => BankError::BadResponse,
    })?;
    match reply.status {
        200 => parse(&reply.body).ok_or(BankError::BadResponse),
        404 => Err(BankError::RequestRefused),
        409 => Err(BankError::Busy),
        413 => Err(BankError::TooManyMovements),
        422 => Err(BankError::HistoryLocked),
        500 => Err(BankError::TokenRejected),
        _ => Err(BankError::Unavailable),
    }
}

// --- The answer (5.3.1.6) -------------------------------------------------------
//
// Values stay raw JSON text until they are read: an amount must never pass
// through `f64`, and the document contradicts itself about the form of dates.
// Unknown fields are ignored.

#[derive(Deserialize)]
struct Answer {
    #[serde(rename = "accountStatement")]
    statement: AccountStatement,
}

#[derive(Deserialize)]
struct AccountStatement {
    info: Info,
    #[serde(rename = "transactionList", default)]
    list: Option<TransactionList>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Info {
    #[serde(default)]
    account_id: Raw,
    #[serde(default)]
    bank_id: Raw,
    #[serde(default)]
    iban: Raw,
    #[serde(default)]
    currency: Raw,
}

#[derive(Deserialize)]
struct TransactionList {
    #[serde(default)]
    transaction: Option<Vec<Transaction>>,
}

/// The columns Splatno uses. The others (bank name, who entered the order,
/// BIC, comment) are not read, so they are never stored.
#[derive(Deserialize)]
struct Transaction {
    #[serde(rename = "column22", default)]
    movement_id: Option<Column>,
    #[serde(rename = "column0", default)]
    date: Option<Column>,
    #[serde(rename = "column1", default)]
    amount: Option<Column>,
    #[serde(rename = "column14", default)]
    currency: Option<Column>,
    #[serde(rename = "column2", default)]
    counter_account: Option<Column>,
    #[serde(rename = "column3", default)]
    counter_bank_code: Option<Column>,
    #[serde(rename = "column10", default)]
    counter_name: Option<Column>,
    #[serde(rename = "column4", default)]
    constant_symbol: Option<Column>,
    #[serde(rename = "column5", default)]
    variable_symbol: Option<Column>,
    #[serde(rename = "column6", default)]
    specific_symbol: Option<Column>,
    #[serde(rename = "column7", default)]
    user_note: Option<Column>,
    #[serde(rename = "column16", default)]
    message: Option<Column>,
    #[serde(rename = "column8", default)]
    kind: Option<Column>,
    #[serde(rename = "column17", default)]
    order_id: Option<Column>,
    #[serde(rename = "column27", default)]
    payer_reference: Option<Column>,
}

#[derive(Deserialize)]
struct Column {
    #[serde(default)]
    value: Raw,
}

/// A JSON value as text; `None` if it is null or missing.
type Raw = Option<Box<RawValue>>;

/// Reads an answer, or `None` if any part Splatno needs is missing or
/// unreadable. One bad movement refuses the whole answer: leaving it out
/// could hide a payment without anyone knowing. The reason is dropped,
/// because a parser's message may quote the data.
fn parse(body: &[u8]) -> Option<Statement> {
    let body = std::str::from_utf8(body).ok()?;
    let answer: Answer = serde_json::from_str(body).ok()?;
    let info = answer.statement.info;
    let transactions = answer
        .statement
        .list
        .and_then(|list| list.transaction)
        .unwrap_or_default();

    let mut movements: Vec<NewMovement> = Vec::with_capacity(transactions.len());
    let mut seen: HashMap<String, usize> = HashMap::with_capacity(transactions.len());
    for transaction in &transactions {
        let movement = read_movement(transaction)?;
        match seen.entry(movement.bank_ref.clone()) {
            Entry::Vacant(entry) => {
                entry.insert(movements.len());
                movements.push(movement);
            }
            // The ID is unique per movement, so the same one twice must be
            // the same movement.
            Entry::Occupied(entry) => {
                if !movements.get(*entry.get())?.same_money(&movement) {
                    return None;
                }
            }
        }
    }
    Some(Statement {
        iban: optional_text(&info.iban, MAX_ACCOUNT_CHARS)?,
        account_id: optional_text(&info.account_id, MAX_ACCOUNT_CHARS)?,
        bank_code: optional_text(&info.bank_id, MAX_ACCOUNT_CHARS)?,
        currency: currency(&info.currency)?,
        movements,
    })
}

fn read_movement(row: &Transaction) -> Option<NewMovement> {
    Some(NewMovement {
        provider: BankProvider::Fio,
        bank_ref: id(value(&row.movement_id))??,
        order_ref: id(value(&row.order_id))?,
        booked_on: date(value(&row.date))?,
        amount: amount(value(&row.amount))?,
        currency: currency(value(&row.currency))?,
        variable_symbol: symbol(value(&row.variable_symbol))?,
        constant_symbol: symbol(value(&row.constant_symbol))?,
        specific_symbol: symbol(value(&row.specific_symbol))?,
        counter_account: optional_text(value(&row.counter_account), MAX_COUNTERPARTY_CHARS)?,
        counter_bank_code: optional_text(value(&row.counter_bank_code), MAX_ACCOUNT_CHARS)?,
        counter_name: optional_text(value(&row.counter_name), MAX_COUNTERPARTY_CHARS)?,
        message: optional_text(value(&row.message), text::MAX_SHORT_CHARS)?,
        user_note: optional_text(value(&row.user_note), text::MAX_SHORT_CHARS)?,
        payer_reference: optional_text(value(&row.payer_reference), text::MAX_SHORT_CHARS)?,
        kind_text: optional_text(value(&row.kind), text::MAX_SHORT_CHARS)?.unwrap_or_default(),
    })
}

/// The document writes an empty column as null; one with a null or missing
/// value counts as empty too.
fn value(column: &Option<Column>) -> &Raw {
    column.as_ref().map_or(&None, |column| &column.value)
}

/// A JSON string, or `None` if the value is something else.
fn string(raw: &RawValue) -> Option<String> {
    serde_json::from_str(raw.get()).ok()
}

/// A JSON string in which each half of a surrogate pair without the other
/// half (`"\ud83d"`, a cut emoji) became U+FFFD, three of them, one per byte.
/// `serde_json` refuses such a string as text but hands it over as bytes.
struct LossyText(String);

impl<'de> Deserialize<'de> for LossyText {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;

        impl serde::de::Visitor<'_> for Visitor {
            type Value = LossyText;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a string")
            }

            fn visit_bytes<E>(self, bytes: &[u8]) -> Result<LossyText, E> {
                Ok(LossyText(String::from_utf8_lossy(bytes).into_owned()))
            }
        }

        deserializer.deserialize_bytes(Visitor)
    }
}

/// The text of a JSON number, or `None` if the value is something else.
fn number(raw: &RawValue) -> Option<&str> {
    let text = raw.get();
    text.starts_with(|c: char| c == '-' || c.is_ascii_digit())
        .then_some(text)
}

/// Cleaned text. The outer `None` means unreadable, the inner one empty.
/// Numbers are accepted: the document's tables call symbols numeric.
/// A damaged character does not make the text unreadable: the payment matters
/// more than its message.
fn optional_text(raw: &Raw, max_chars: usize) -> Option<Option<String>> {
    let Some(raw) = raw else {
        return Some(None);
    };
    let value = match number(raw) {
        Some(number) => number.to_owned(),
        None => serde_json::from_str::<LossyText>(raw.get()).ok()?.0,
    };
    Some(text::sanitize(&value, max_chars))
}

/// A payment symbol. One over the limit counts as empty: cutting it could
/// make it the symbol of another invoice. `None` as in [`optional_text`].
fn symbol(raw: &Raw) -> Option<Option<String>> {
    let symbol = optional_text(raw, usize::MAX)?;
    Some(symbol.filter(|symbol| symbol.chars().count() <= MAX_SYMBOL_CHARS))
}

/// An ID as plain digits, from a number or a string. The document gives
/// different lengths in different places (10 and 12), so none is checked.
/// `None` as in [`optional_text`].
fn id(raw: &Raw) -> Option<Option<String>> {
    let Some(raw) = raw else {
        return Some(None);
    };
    let value = match number(raw) {
        Some(number) => number.to_owned(),
        None => string(raw)?,
    };
    let digits = value.trim();
    if digits.is_empty() {
        return Some(None);
    }
    digits
        .bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| Some(digits.to_owned()))
}

/// Three ASCII letters (ISO 4217).
fn currency(raw: &Raw) -> Option<String> {
    let code = string(raw.as_ref()?)?;
    let code = code.trim();
    (code.len() == 3 && code.bytes().all(|b| b.is_ascii_alphabetic()))
        .then(|| code.to_ascii_uppercase())
}

/// An exact amount from the number text. More than two decimal places that
/// are not zero, or a value no invoice can have, is unreadable.
fn amount(raw: &Raw) -> Option<Amount> {
    let text = number(raw.as_ref()?)?;
    if text.len() > MAX_NUMBER_CHARS {
        return None;
    }
    let value = match text.split_once(['e', 'E']) {
        // `from_scientific` rounds a mantissa that is too long, so check it.
        Some((mantissa, _)) => {
            Decimal::from_str_exact(mantissa).ok()?;
            Decimal::from_scientific(text).ok()?
        }
        None => Decimal::from_str_exact(text).ok()?,
    };
    Amount::from_decimal_exact(value).filter(|amount| amount.is_within_limit())
}

/// The booking day. The document's table says `rrrr-mm-dd+GMT`, its JSON
/// example has milliseconds since 1970 at local midnight; both are read.
fn date(raw: &Raw) -> Option<NaiveDate> {
    let raw = raw.as_ref()?;
    match number(raw) {
        Some(epoch_ms) => prague_date(epoch_ms.parse().ok()?),
        None => local_date(&string(raw)?),
    }
}

/// `YYYY-MM-DD`, optionally with an offset (`Z`, `+0200`, `+02:00`). The date
/// is the bank's local day already, so the offset must not shift it. The years
/// are limited as in [`prague_date`].
fn local_date(text: &str) -> Option<NaiveDate> {
    let (day, offset) = text.split_at_checked(10)?;
    let shape_ok = day.bytes().enumerate().all(|(index, b)| match index {
        4 | 7 => b == b'-',
        _ => b.is_ascii_digit(),
    });
    let offset_ok = match offset.as_bytes() {
        [] | [b'Z'] => true,
        [b'+' | b'-', digits @ ..] => match digits {
            [h1, h2, b':', m1, m2] | [h1, h2, m1, m2] => {
                [h1, h2, m1, m2].iter().all(|b| b.is_ascii_digit())
            }
            _ => false,
        },
        _ => false,
    };
    if !shape_ok || !offset_ok {
        return None;
    }
    NaiveDate::parse_from_str(day, "%Y-%m-%d")
        .ok()
        .filter(|day| YEARS.contains(&day.year()))
}

#[cfg(test)]
mod tests {
    use chrono::{TimeZone, Utc};

    use super::*;
    use crate::domain::bank_movement::{BankProvider, NewMovement};
    use crate::money::{Amount, MAX_ABS_MINOR};

    /// 64 characters, obviously not a real token.
    const TOKEN: &str = "FakeTokenFakeTokenFakeTokenFakeTokenFakeTokenFakeTokenFakeTokenF";
    /// Written in the shape of the document's example (5.3.1.6), made-up data.
    const STATEMENT: &str = include_str!("../../tests/fixtures/fio/statement.json");
    const EMPTY: &str = include_str!("../../tests/fixtures/fio/empty.json");
    const MAINTENANCE: &str = include_str!("../../tests/fixtures/fio/maintenance.html");

    const INFO: &str = r#"{"accountId":"1000000005","bankId":"2010","currency":"CZK","iban":"CZ8920100000001000000005"}"#;

    fn date(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).expect("valid date")
    }

    fn request() -> FioRequest {
        let token = BankToken::parse(TOKEN).expect("token");
        FioRequest::new(token, date(2026, 9, 7), date(2026, 12, 5))
    }

    fn read(status: u16, body: &str) -> Result<Statement, BankError> {
        read_reply(Ok(Reply {
            status,
            body: body.as_bytes().to_vec(),
        }))
    }

    /// The columns of a valid movement as raw JSON values.
    const VALID: [(&str, &str); 4] = [
        ("column22", "1148734530"),
        ("column0", "\"2026-12-10+0100\""),
        ("column1", "8500.00"),
        ("column14", "\"CZK\""),
    ];

    /// A movement with `changes` over [`VALID`]; `None` leaves a column out.
    fn movement(changes: &[(&str, Option<&str>)]) -> String {
        let mut columns: Vec<(&str, &str)> = VALID.to_vec();
        for (name, value) in changes {
            columns.retain(|(column, _)| column != name);
            if let Some(value) = value {
                columns.push((name, value));
            }
        }
        let columns: Vec<String> = columns
            .iter()
            .map(|(name, value)| format!(r#""{name}":{{"value":{value},"name":"x","id":1}}"#))
            .collect();
        format!("{{{}}}", columns.join(","))
    }

    fn body(movements: &[String]) -> String {
        format!(
            r#"{{"accountStatement":{{"info":{INFO},"transactionList":{{"transaction":[{}]}}}}}}"#,
            movements.join(",")
        )
    }

    fn read_one(changes: &[(&str, Option<&str>)]) -> Result<NewMovement, BankError> {
        let mut statement = read(200, &body(&[movement(changes)]))?;
        assert_eq!(statement.movements.len(), 1);
        Ok(statement.movements.remove(0))
    }

    fn amount(json: &str) -> Result<i64, BankError> {
        read_one(&[("column1", Some(json))]).map(|m| m.amount.minor())
    }

    fn booked_on(json: &str) -> Result<NaiveDate, BankError> {
        read_one(&[("column0", Some(json))]).map(|m| m.booked_on)
    }

    fn booked_at(y: i32, m: u32, d: u32, h: u32, min: u32) -> Result<NaiveDate, BankError> {
        let at = Utc
            .with_ymd_and_hms(y, m, d, h, min, 0)
            .single()
            .expect("valid time");
        booked_on(&at.timestamp_millis().to_string())
    }

    // --- AC-1, AC-17: the request -------------------------------------------

    #[test]
    fn url_is_the_periods_endpoint_with_padded_iso_dates() {
        assert_eq!(
            request().url(),
            format!(
                "https://fioapi.fio.cz/v1/rest/periods/{TOKEN}/2026-09-07/2026-12-05/transactions.json"
            )
        );
        assert_eq!(request().window(), (date(2026, 9, 7), date(2026, 12, 5)));
    }

    #[test]
    fn request_debug_hides_the_token_and_the_url() {
        for text in [format!("{:?}", request()), format!("{:#?}", request())] {
            assert!(!text.contains(TOKEN), "{text}");
            assert!(!text.contains("fioapi"), "{text}");
        }
    }

    // --- AC-5: status codes ---------------------------------------------------

    #[test]
    fn statuses_map_to_the_documented_errors() {
        for (status, expected) in [
            (404, BankError::RequestRefused),
            (409, BankError::Busy),
            (413, BankError::TooManyMovements),
            (422, BankError::HistoryLocked),
            (500, BankError::TokenRejected),
            (503, BankError::Unavailable),
            (502, BankError::Unavailable),
            (429, BankError::Unavailable),
            (401, BankError::Unavailable),
            (301, BankError::Unavailable),
            (302, BankError::Unavailable),
            (204, BankError::Unavailable),
        ] {
            // The body of a refusal is not documented, so it is never read,
            // not even when it looks like a statement.
            for body in ["", MAINTENANCE, STATEMENT] {
                assert_eq!(read(status, body), Err(expected), "status {status}");
            }
        }
    }

    #[test]
    fn transport_failures_map_to_errors() {
        assert_eq!(
            read_reply(Err(TransportFailure::Unavailable)),
            Err(BankError::Unavailable)
        );
        assert_eq!(
            read_reply(Err(TransportFailure::TooLarge)),
            Err(BankError::BadResponse)
        );
    }

    #[test]
    fn unreadable_success_is_a_bad_response() {
        let valid = body(&[movement(&[])]);
        // Proves that the damaged variants below fail for their damage.
        assert!(read(200, &valid).is_ok());
        let truncated = &valid[..valid.len() - 3];
        for body in [
            "",
            "null",
            "[]",
            "{}",
            MAINTENANCE,
            truncated,
            r#"{"accountStatement":null}"#,
            r#"{"accountStatement":{"transactionList":null}}"#,
            r#"{"accountStatement":{"info":null,"transactionList":null}}"#,
        ] {
            assert_eq!(read(200, body), Err(BankError::BadResponse), "{body}");
        }
        let invalid_utf8 = Reply {
            status: 200,
            body: vec![b'{', b'"', 0xff, 0xfe, b'"', b'}'],
        };
        assert_eq!(read_reply(Ok(invalid_utf8)), Err(BankError::BadResponse));
    }

    // --- The documented shape -------------------------------------------------

    #[test]
    fn reads_the_documented_shape() {
        let statement = read(200, STATEMENT).expect("statement");
        assert_eq!(statement.iban.as_deref(), Some("CZ8920100000001000000005"));
        assert_eq!(statement.account_id.as_deref(), Some("1000000005"));
        assert_eq!(statement.bank_code.as_deref(), Some("2010"));
        assert_eq!(statement.currency, "CZK");
        assert_eq!(statement.movements.len(), 3);
        assert_eq!(
            statement.movements[0],
            NewMovement {
                provider: BankProvider::Fio,
                bank_ref: "1148734530".into(),
                order_ref: Some("2105685816".into()),
                booked_on: date(2026, 12, 10),
                amount: Amount::from_minor(850_000),
                currency: "CZK".into(),
                variable_symbol: Some("0020260001".into()),
                constant_symbol: Some("0558".into()),
                specific_symbol: None,
                counter_account: Some("1234567890".into()),
                counter_bank_code: Some("9999".into()),
                counter_name: Some("Odběratel s.r.o.".into()),
                message: Some("Faktura 20260001".into()),
                user_note: Some("Odběratel s.r.o.".into()),
                payer_reference: Some("OBJ-7".into()),
                kind_text: "Bezhotovostní příjem".into(),
            }
        );
        // A payment and its fee share the order but keep their own IDs.
        assert_eq!(statement.movements[1].amount.minor(), -125_001);
        assert_eq!(statement.movements[2].amount.minor(), -1_000);
        assert_eq!(
            statement.movements[1].order_ref,
            statement.movements[2].order_ref
        );
        assert_ne!(
            statement.movements[1].bank_ref,
            statement.movements[2].bank_ref
        );
    }

    // --- AC-6: amounts --------------------------------------------------------

    #[test]
    fn amounts_are_exact() {
        for (json, minor) in [
            ("1.00", 100),
            ("-1.00", -100),
            ("1", 100),
            ("0.1", 10),
            ("0.2", 20),
            ("0.30", 30),
            ("0.01", 1),
            ("-0.01", -1),
            // Values that lose a haléř when multiplied by 100 as f64.
            ("0.29", 29),
            ("1.15", 115),
            ("4.35", 435),
            ("19.99", 1_999),
            ("1001.13", 100_113),
            ("-8.41", -841),
            ("12345678901.23", 1_234_567_890_123),
            ("999999999999.99", 99_999_999_999_999),
            // Trailing zeros are not extra precision.
            ("8500.000", 850_000),
            // Java prints large doubles like this.
            ("1.0E7", 1_000_000_000),
            ("1.234567E4", 1_234_567),
            ("-1.5e3", -150_000),
        ] {
            assert_eq!(amount(json), Ok(minor), "{json}");
        }
    }

    #[test]
    fn amounts_that_are_not_whole_minor_units_are_refused() {
        assert_eq!(amount("0.01"), Ok(1));
        for json in ["0.005", "1.001", "-8500.999", "0.30000000000000004", "1E-3"] {
            assert_eq!(amount(json), Err(BankError::BadResponse), "{json}");
        }
    }

    #[test]
    fn amounts_out_of_range_are_refused() {
        assert_eq!(amount("1000000000000.00"), Ok(MAX_ABS_MINOR));
        for json in [
            "1000000000000.01",
            "-1000000000000.01",
            "92233720368547758.08",
            "184467440737095516.17",
            "79228162514264337593543950336",
            "1E30",
            "1e400",
        ] {
            assert_eq!(amount(json), Err(BankError::BadResponse), "{json}");
        }
        // Longer than any amount: refused before any arithmetic.
        let long = format!("1.{}", "0".repeat(60));
        assert_eq!(amount(&long), Err(BankError::BadResponse));
    }

    // --- AC-7: dates ----------------------------------------------------------

    #[test]
    fn both_documented_date_forms_are_read() {
        assert_eq!(booked_on("1340661600000"), Ok(date(2012, 6, 26)));
        for json in [
            "\"2012-07-27+0200\"",
            "\"2012-07-27+02:00\"",
            "\"2012-07-27-0500\"",
            "\"2012-07-27Z\"",
            "\"2012-07-27\"",
        ] {
            assert_eq!(booked_on(json), Ok(date(2012, 7, 27)), "{json}");
        }
    }

    /// Clocks change at 01:00 UTC on the last Sunday of March and October
    /// (Directive 2000/84/EC, art. 2 and 3): 29 March and 25 October 2026.
    #[test]
    fn epoch_dates_are_prague_days_around_clock_changes() {
        // Local midnights, as the bank sends them.
        assert_eq!(booked_at(2026, 3, 27, 23, 0), Ok(date(2026, 3, 28)));
        assert_eq!(booked_at(2026, 3, 28, 23, 0), Ok(date(2026, 3, 29)));
        assert_eq!(booked_at(2026, 3, 29, 22, 0), Ok(date(2026, 3, 30)));
        assert_eq!(booked_at(2026, 10, 23, 22, 0), Ok(date(2026, 10, 24)));
        assert_eq!(booked_at(2026, 10, 24, 22, 0), Ok(date(2026, 10, 25)));
        assert_eq!(booked_at(2026, 10, 25, 23, 0), Ok(date(2026, 10, 26)));
        // The same UTC time falls on different sides of midnight in winter
        // and summer time.
        assert_eq!(booked_at(2026, 3, 28, 22, 30), Ok(date(2026, 3, 28)));
        assert_eq!(booked_at(2026, 3, 29, 22, 30), Ok(date(2026, 3, 30)));
        assert_eq!(booked_at(2026, 10, 24, 22, 30), Ok(date(2026, 10, 25)));
        assert_eq!(booked_at(2026, 10, 25, 22, 30), Ok(date(2026, 10, 25)));
        // The next year has other dates: 28 March and 31 October.
        assert_eq!(booked_at(2027, 3, 27, 22, 30), Ok(date(2027, 3, 27)));
        assert_eq!(booked_at(2027, 3, 28, 22, 30), Ok(date(2027, 3, 29)));
        assert_eq!(booked_at(2027, 10, 30, 22, 30), Ok(date(2027, 10, 31)));
        assert_eq!(booked_at(2027, 10, 31, 22, 30), Ok(date(2027, 10, 31)));
    }

    #[test]
    fn epoch_dates_around_new_year() {
        assert_eq!(booked_at(2026, 12, 31, 22, 59), Ok(date(2026, 12, 31)));
        assert_eq!(booked_at(2026, 12, 31, 23, 0), Ok(date(2027, 1, 1)));
        assert_eq!(booked_at(2028, 2, 28, 23, 0), Ok(date(2028, 2, 29)));
    }

    #[test]
    fn unreadable_dates_are_refused() {
        assert!(booked_on("\"2012-07-27+0200\"").is_ok());
        for json in [
            "\"\"",
            "\" \"",
            "\"27.07.2012\"",
            "\"2012-02-30\"",
            "\"2012-07-27x\"",
            "\"2012-07-27+02\"",
            "\"2012-7-27\"",
            "\"\u{017e}\u{017e}\u{017e}\u{017e}\u{017e}\u{017e}\"",
            "1340661600000.5",
            // Outside 2000 to 2100: seconds instead of milliseconds, or junk.
            "0",
            "1340661600",
            "-1340661600000",
            "99999999999999999999",
            "true",
        ] {
            assert_eq!(booked_on(json), Err(BankError::BadResponse), "{json}");
        }
    }

    #[test]
    fn a_string_date_has_the_same_year_limits_as_an_epoch_date() {
        assert_eq!(booked_on("\"2000-01-01+0100\""), Ok(date(2000, 1, 1)));
        assert_eq!(booked_on("\"2100-12-31+0100\""), Ok(date(2100, 12, 31)));
        for json in [
            "\"1999-12-31+0100\"",
            "\"2101-01-01+0100\"",
            "\"0001-01-01\"",
            "\"9999-12-31\"",
        ] {
            assert_eq!(booked_on(json), Err(BankError::BadResponse), "{json}");
        }
    }

    // --- AC-8: tolerance --------------------------------------------------------

    const OPTIONAL: [&str; 11] = [
        "column17", "column5", "column4", "column6", "column2", "column3", "column10", "column16",
        "column7", "column27", "column8",
    ];

    fn assert_optional_fields_empty(movement: &NewMovement) {
        for value in [
            &movement.order_ref,
            &movement.variable_symbol,
            &movement.constant_symbol,
            &movement.specific_symbol,
            &movement.counter_account,
            &movement.counter_bank_code,
            &movement.counter_name,
            &movement.message,
            &movement.user_note,
            &movement.payer_reference,
        ] {
            assert_eq!(value, &None);
        }
        assert_eq!(movement.kind_text, "");
    }

    #[test]
    fn absent_null_and_blank_columns_are_empty() {
        assert_optional_fields_empty(&read_one(&[]).expect("absent"));

        let null_values = OPTIONAL.map(|name| (name, Some("null")));
        assert_optional_fields_empty(&read_one(&null_values).expect("null values"));

        let blank: Vec<_> = OPTIONAL
            .iter()
            .filter(|name| **name != "column17")
            .map(|name| (*name, Some("\" \"")))
            .collect();
        assert_optional_fields_empty(&read_one(&blank).expect("blank text"));

        // The document's example writes whole columns as null.
        let nulls: String = OPTIONAL.map(|name| format!(",\"{name}\":null")).concat();
        let movement = movement(&[]);
        let with_nulls = format!("{}{nulls}}}", &movement[..movement.len() - 1]);
        let statement = read(200, &body(&[with_nulls])).expect("null columns");
        assert_optional_fields_empty(&statement.movements[0]);
    }

    #[test]
    fn symbols_keep_leading_zeros_and_may_be_numbers() {
        let movement = read_one(&[
            ("column5", Some("\" 0001 \"")),
            ("column4", Some("\"0558\"")),
            ("column6", Some("42")),
        ])
        .expect("movement");
        assert_eq!(movement.variable_symbol.as_deref(), Some("0001"));
        assert_eq!(movement.constant_symbol.as_deref(), Some("0558"));
        assert_eq!(movement.specific_symbol.as_deref(), Some("42"));
    }

    #[test]
    fn period_without_movements_is_an_empty_statement() {
        let empty = read(200, EMPTY).expect("null list");
        assert_eq!(empty.movements, vec![]);
        assert_eq!(empty.currency, "CZK");
        for tail in [
            "",
            r#","transactionList":null"#,
            r#","transactionList":{}"#,
            r#","transactionList":{"transaction":null}"#,
            r#","transactionList":{"transaction":[]}"#,
        ] {
            let body = format!(r#"{{"accountStatement":{{"info":{INFO}{tail}}}}}"#);
            let statement = read(200, &body).expect(tail);
            assert_eq!(statement.movements, vec![], "{tail}");
        }
    }

    #[test]
    fn unknown_fields_are_ignored() {
        let body = format!(
            r#"{{"new":1,"accountStatement":{{"info":{},"new":[],"transactionList":{{"new":{{}},"transaction":[{}]}}}}}}"#,
            INFO.replace('}', r#","new":"x"}"#),
            movement(&[
                ("column99", Some("\"later\"")),
                ("column12", Some("\"Demo banka\"")),
            ]),
        );
        assert_eq!(read(200, &body).expect("statement").movements.len(), 1);
    }

    #[test]
    fn ids_may_be_numbers_or_text_of_any_length() {
        for (json, expected) in [
            ("1148734530", "1148734530"),
            ("123456789012", "123456789012"),
            ("\"1148734530\"", "1148734530"),
            ("9007199254740993", "9007199254740993"),
        ] {
            let movement = read_one(&[("column22", Some(json)), ("column17", Some(json))])
                .unwrap_or_else(|error| panic!("{json}: {error}"));
            assert_eq!(movement.bank_ref, expected);
            assert_eq!(movement.order_ref.as_deref(), Some(expected));
        }
    }

    // --- AC-9: strictness -------------------------------------------------------

    #[test]
    fn movement_without_a_mandatory_column_refuses_the_whole_answer() {
        assert!(read(200, &body(&[movement(&[])])).is_ok());
        for (column, _) in VALID {
            for value in [None, Some("null"), Some("\"\""), Some("\" \""), Some("{}")] {
                let answer = body(&[
                    movement(&[("column22", Some("1"))]),
                    movement(&[(column, value)]),
                ]);
                assert_eq!(
                    read(200, &answer),
                    Err(BankError::BadResponse),
                    "{column} = {value:?}"
                );
            }
        }
        // The column itself is null, as the document writes empty columns.
        let without = movement(&[("column1", None)]);
        let nulled = format!("{},\"column1\":null}}", &without[..without.len() - 1]);
        assert_eq!(read(200, &body(&[nulled])), Err(BankError::BadResponse));
    }

    #[test]
    fn malformed_mandatory_values_refuse_the_answer() {
        assert!(read_one(&[]).is_ok());
        for (column, value) in [
            ("column22", "1.5"),
            ("column22", "\"abc\""),
            ("column1", "\"abc\""),
            ("column1", "true"),
            ("column14", "\"CZ\""),
            ("column14", "\"CZKK\""),
            ("column14", "\"C1K\""),
            ("column14", "203"),
        ] {
            assert_eq!(
                read_one(&[(column, Some(value))]),
                Err(BankError::BadResponse),
                "{column} = {value}"
            );
        }
    }

    #[test]
    fn repeated_movement_is_kept_once_only_if_identical() {
        let twice = body(&[movement(&[]), movement(&[])]);
        assert_eq!(read(200, &twice).expect("same twice").movements.len(), 1);
        for change in [
            ("column1", "8500.01"),
            ("column0", "\"2026-12-11+0100\""),
            ("column14", "\"EUR\""),
        ] {
            let conflicting = body(&[movement(&[]), movement(&[(change.0, Some(change.1))])]);
            assert_eq!(
                read(200, &conflicting),
                Err(BankError::BadResponse),
                "{change:?}"
            );
        }
    }

    // --- AC-34: untrusted text ----------------------------------------------------

    #[test]
    fn bank_text_is_cleaned() {
        let clean = |json: &str| {
            read_one(&[("column10", Some(json))])
                .expect("movement")
                .counter_name
        };
        assert_eq!(
            clean(r#""  Příliš žluťoučký kůň  ""#).as_deref(),
            Some("Příliš žluťoučký kůň")
        );
        // Control characters become spaces.
        assert_eq!(clean(r#""a\u0007b\nc""#).as_deref(), Some("a b c"));
        // Bidi controls, zero-width characters and the byte order mark go.
        assert_eq!(
            clean(r#""\uFEFFOd\u202Eb\u2066\u2069\u200B\u200Fěratel""#).as_deref(),
            Some("Odběratel")
        );
        assert_eq!(clean(r#""\u202E\u200B \u0000""#), None);
        // Markup is text; escaping is the screen's job.
        assert_eq!(
            clean(r#""<img src=x onerror=alert(1)>""#).as_deref(),
            Some("<img src=x onerror=alert(1)>")
        );
    }

    /// `"\ud83d"` is half of an emoji that a system on the way cut in two.
    /// The payment matters more than its message.
    #[test]
    fn half_an_emoji_in_a_message_does_not_block_the_account() {
        for column in ["column16", "column7", "column27", "column10", "column8"] {
            let movement = read_one(&[(column, Some(r#""Diky \ud83d""#))])
                .unwrap_or_else(|error| panic!("{column}: {error}"));
            let text = match column {
                "column16" => movement.message,
                "column7" => movement.user_note,
                "column27" => movement.payer_reference,
                "column10" => movement.counter_name,
                _ => Some(movement.kind_text),
            }
            .expect("the readable part");
            assert!(text.starts_with("Diky"), "{column}: {text:?}");
        }
        // A whole emoji is kept as it is.
        let whole = read_one(&[("column16", Some(r#""Diky \ud83d\ude00""#))]).expect("movement");
        assert_eq!(whole.message.as_deref(), Some("Diky \u{1f600}"));
        // What a movement cannot do without is still read strictly.
        for (column, value) in [
            ("column22", r#""1\ud83d""#),
            ("column0", r#""2026-12-10\ud83d""#),
            ("column14", r#""CZK\ud83d""#),
        ] {
            assert_eq!(
                read_one(&[(column, Some(value))]),
                Err(BankError::BadResponse),
                "{column}"
            );
        }
    }

    /// Half of a symbol is another symbol, so one over the limit is none.
    #[test]
    fn a_symbol_over_the_limit_is_dropped_whole() {
        let digits = |count: usize| format!("\"{}\"", "7".repeat(count));
        let symbols = |json: &str| {
            let movement = read_one(&[
                ("column5", Some(json)),
                ("column4", Some(json)),
                ("column6", Some(json)),
            ])
            .expect("the movement itself is readable");
            [
                movement.variable_symbol,
                movement.constant_symbol,
                movement.specific_symbol,
            ]
        };
        let longest = Some("7".repeat(20));
        assert_eq!(symbols(&digits(20)), [(); 3].map(|()| longest.clone()));
        for count in [21, 22, 600] {
            assert_eq!(symbols(&digits(count)), [None, None, None], "{count}");
        }
    }

    /// The document allows 255 characters in columns 2 and 10.
    #[test]
    fn account_and_name_keep_the_documented_255_characters() {
        for (sent, kept) in [(255, 255), (256, 255), (600, 255)] {
            let long = format!("\"{}\"", "ž".repeat(sent));
            let movement =
                read_one(&[("column2", Some(&long)), ("column10", Some(&long))]).expect("movement");
            for value in [movement.counter_account, movement.counter_name] {
                let chars = value.expect("text").chars().count();
                assert_eq!(chars, kept, "{sent} characters sent");
            }
        }
    }

    #[test]
    fn bank_text_is_cut_to_its_limit_in_characters() {
        let long = format!("\"{}\"", "ž".repeat(600));
        let movement = read_one(&[
            ("column5", Some(&long)),
            ("column4", Some(&long)),
            ("column6", Some(&long)),
            ("column2", Some(&long)),
            ("column10", Some(&long)),
            ("column16", Some(&long)),
            ("column7", Some(&long)),
            ("column27", Some(&long)),
        ])
        .expect("movement");
        for (value, limit) in [
            (&movement.counter_account, 255),
            (&movement.counter_name, 255),
            (&movement.message, 500),
            (&movement.user_note, 500),
            (&movement.payer_reference, 500),
        ] {
            assert_eq!(value.as_deref(), Some("ž".repeat(limit).as_str()));
        }
        // A symbol is never cut, see `a_symbol_over_the_limit_is_dropped_whole`.
        for symbol in [
            &movement.variable_symbol,
            &movement.constant_symbol,
            &movement.specific_symbol,
        ] {
            assert_eq!(symbol, &None);
        }
    }
}
