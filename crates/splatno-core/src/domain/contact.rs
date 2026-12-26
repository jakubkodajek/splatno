//! Customers (F2).

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::domain::address::Address;
use crate::domain::language::Language;
use crate::domain::profile::{
    MAX_DUE_DAYS, check_dic_field, check_email_field, check_ico_field, check_texts, non_empty,
    normalize_id,
};
use crate::domain::text;
use crate::error::{Issue, IssueCode};

/// A stored contact.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Contact {
    pub id: i64,
    #[serde(flatten)]
    pub data: ContactData,
    /// The invoice design this customer's invoices use; `None` is the
    /// built-in look. Set with `service::designs::set_contact_design`, not
    /// with the contact form, so saving a contact never resets it.
    #[serde(default)]
    pub design_id: Option<i64>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// The editable part of a contact; used for create and update.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ContactData {
    pub name: String,
    pub ico: Option<String>,
    pub dic: Option<String>,
    pub address: Address,
    pub email: Option<String>,
    /// Overrides the profile's default due days for this customer.
    pub default_due_days: Option<u32>,
    pub language: Language,
    /// Raw ARES response kept as evidence of where the data came from.
    pub ares_snapshot: Option<serde_json::Value>,
    pub ares_fetched_at: Option<DateTime<Utc>>,
}

impl ContactData {
    pub fn normalized(mut self) -> Self {
        self.name = self.name.trim().to_owned();
        self.ico = normalize_id(self.ico);
        self.dic = normalize_id(self.dic).map(|dic| dic.to_ascii_uppercase());
        self.address = self.address.normalized();
        self.email = non_empty(self.email);
        self
    }

    /// Checks run on save. The address may be incomplete here; issuing an
    /// invoice requires it.
    pub fn validate(&self) -> Vec<Issue> {
        let mut issues = Vec::new();
        if self.name.is_empty() {
            issues.push(Issue::new(IssueCode::Required, "contact.name"));
        }
        check_texts(
            &mut issues,
            &[
                (&self.name, "contact.name", text::MAX_NAME_CHARS),
                (
                    &self.address.street,
                    "contact.address.street",
                    text::MAX_NAME_CHARS,
                ),
                (
                    &self.address.city,
                    "contact.address.city",
                    text::MAX_NAME_CHARS,
                ),
                (
                    &self.address.postal_code,
                    "contact.address.postal_code",
                    text::MAX_NAME_CHARS,
                ),
                (
                    self.email.as_deref().unwrap_or(""),
                    "contact.email",
                    text::MAX_SHORT_CHARS,
                ),
            ],
        );
        check_ico_field(self.ico.as_deref(), "contact.ico", &mut issues);
        check_dic_field(self.dic.as_deref(), "contact.dic", &mut issues);
        check_email_field(self.email.as_deref(), "contact.email", &mut issues);
        if !self.address.has_valid_country() {
            issues.push(Issue::new(
                IssueCode::InvalidFormat,
                "contact.address.country",
            ));
        }
        if self.default_due_days.is_some_and(|d| d > MAX_DUE_DAYS) {
            issues.push(Issue::new(
                IssueCode::OutOfRange,
                "contact.default_due_days",
            ));
        }
        issues
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_required_and_ico_checked() {
        let data = ContactData {
            name: "  ".into(),
            ico: Some("1234 5678".into()),
            ..ContactData::default()
        }
        .normalized();
        let issues = data.validate();
        assert_eq!(issues[0], Issue::new(IssueCode::Required, "contact.name"));
        assert_eq!(
            issues[1],
            Issue::new(IssueCode::InvalidChecksum, "contact.ico")
        );
    }
}
