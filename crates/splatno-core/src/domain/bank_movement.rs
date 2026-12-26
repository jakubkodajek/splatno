//! Movements downloaded from a bank account.

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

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

/// A stored movement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BankMovement {
    pub id: i64,
    pub bank_account_id: i64,
    #[serde(flatten)]
    pub data: NewMovement,
    /// The user marked it as "not an invoice payment".
    pub dismissed: bool,
}
