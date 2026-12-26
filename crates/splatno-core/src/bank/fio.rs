//! Fio banka API (API Bankovnictví v1.9, 16.10.2025,
//! <https://www.fio.cz/docs/cz/API_Bankovnictvi.pdf>).
//!
//! Only `periods` is used. The bank's `last` cursor belongs to the token and
//! loses movements when two programs share it, so Splatno keeps its own.

use std::fmt;

use chrono::NaiveDate;

use super::{BankError, BankToken, Reply, Statement, TransportFailure};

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

/// Turns the outcome of a request into a statement or a stable error.
///
/// Skeleton: refuses every answer.
pub fn read_reply(_reply: Result<Reply, TransportFailure>) -> Result<Statement, BankError> {
    Err(BankError::BadResponse)
}
