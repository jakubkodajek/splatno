//! Bank connections, the movements downloaded through them, and what the
//! user decided about the movements.

use chrono::{DateTime, Days, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::domain::actor::Actor;
use crate::domain::payment_match::MatchKind;
use crate::money::Amount;

text_enum! {
    /// Where the movements of an account come from.
    pub enum BankProvider {
        /// Not connected.
        None => "none",
        Fio => "fio",
        /// Known to the data model, not available yet.
        Moneta => "moneta",
        /// A bank Splatno cannot connect to.
        Other => "other",
    }
}

/// A movement as the bank reported it, before it is stored. Text is already
/// cleaned; an empty column is `None`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewMovement {
    pub provider: BankProvider,
    /// The bank's ID of the movement (Fio: ID pohybu), digits as text.
    pub bank_ref: String,
    /// The payment order (Fio: ID pokynu). A reversal shares it with the
    /// movement it reverses.
    pub order_ref: Option<String>,
    pub booked_on: NaiveDate,
    /// Negative = outgoing.
    pub amount: Amount,
    /// ISO 4217 code as the bank sent it; wider than
    /// [`crate::money::Currency`].
    pub currency: String,
    pub variable_symbol: Option<String>,
    pub constant_symbol: Option<String>,
    pub specific_symbol: Option<String>,
    pub counter_account: Option<String>,
    pub counter_bank_code: Option<String>,
    pub counter_name: Option<String>,
    /// Message for the recipient (Fio column16).
    pub message: Option<String>,
    /// The account owner's own note (Fio column7).
    pub user_note: Option<String>,
    /// The payer's reference (Fio column27).
    pub payer_reference: Option<String>,
    /// The bank's name for the kind of movement. Display only: the texts are
    /// not a stable list, so no rule may depend on them.
    pub kind_text: String,
}

impl NewMovement {
    /// Whether two reports of one movement agree on the facts that matter.
    /// Texts may differ; the first one is kept.
    pub fn same_money(&self, other: &NewMovement) -> bool {
        self.booked_on == other.booked_on && self.same_amount(other)
    }

    /// Whether two reports agree on amount and currency, whatever the day.
    pub fn same_amount(&self, other: &NewMovement) -> bool {
        (self.amount, &self.currency) == (other.amount, &other.currency)
    }
}

/// Days that no request covered, both included.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DateGap {
    pub from: NaiveDate,
    pub to: NaiveDate,
}

impl DateGap {
    /// The shortest gap that holds both; the days between them count too.
    pub fn widened(self, other: DateGap) -> DateGap {
        DateGap {
            from: self.from.min(other.from),
            to: self.to.max(other.to),
        }
    }

    /// The part before `day`, if there is any.
    pub fn before(self, day: NaiveDate) -> Option<DateGap> {
        (self.from < day).then(|| DateGap {
            from: self.from,
            to: self.to.min(day - Days::new(1)),
        })
    }
}

/// A stored movement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BankMovement {
    pub id: i64,
    pub bank_account_id: i64,
    #[serde(flatten)]
    pub data: NewMovement,
    /// The user marked it as "not an invoice payment", or has seen that the
    /// bank reversed this confirmed payment.
    pub dismissed: bool,
}

/// The connection of a bank account, as stored. The token is not here; it
/// lives in the OS keychain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BankConnection {
    pub bank_account_id: i64,
    pub provider: BankProvider,
    /// When a token was last put in the keychain; `None` if none is there.
    pub token_saved_at: Option<DateTime<Utc>>,
    pub verified_at: Option<DateTime<Utc>>,
    /// Start or end of the last request, whichever is later.
    pub last_request_at: Option<DateTime<Utc>>,
    pub last_success_at: Option<DateTime<Utc>>,
    /// Movements up to and including this day were downloaded.
    pub synced_to: Option<NaiveDate>,
    /// Days that can no longer be downloaded, until the user has checked them.
    pub gap: Option<DateGap>,
    /// The code of a failed request, until the bank accepts the token again.
    pub last_error: Option<String>,
    pub last_error_at: Option<DateTime<Utc>>,
    /// The code of a download whose movements could not be stored, until a
    /// download succeeds. Older than `last_error` if both are set.
    pub download_error: Option<String>,
    pub download_error_at: Option<DateTime<Utc>>,
    pub updated_at: DateTime<Utc>,
}

/// A stored movement with its timestamps, for exports.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MovementRecord {
    #[serde(flatten)]
    pub movement: BankMovement,
    pub downloaded_at: DateTime<Utc>,
    pub dismissed_at: Option<DateTime<Utc>>,
}

/// A confirmed payment. The database refuses updates and deletes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaymentLink {
    pub movement_id: i64,
    pub invoice_id: Uuid,
    /// What the user confirmed.
    pub match_kind: MatchKind,
    pub created_by: Actor,
    pub created_at: DateTime<Utc>,
}

/// An invoice the user does not want suggested for a movement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatchRejection {
    pub movement_id: i64,
    pub invoice_id: Uuid,
    pub created_at: DateTime<Utc>,
}
