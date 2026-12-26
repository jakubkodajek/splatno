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

/// A partial change of a contact: `None` leaves a field as it is. Used by
/// front ends that edit one field at a time (the MCP server), so the change
/// is applied inside the write transaction and cannot undo an edit made
/// meanwhile in another front end.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ContactPatch {
    pub name: Option<String>,
    pub ico: Option<String>,
    pub dic: Option<String>,
    pub address: Option<AddressPatch>,
    pub email: Option<String>,
    pub default_due_days: Option<u32>,
    pub language: Option<Language>,
}

/// A partial change of an address; see [`ContactPatch`].
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AddressPatch {
    pub street: Option<String>,
    pub city: Option<String>,
    pub postal_code: Option<String>,
    pub country: Option<String>,
}

impl ContactPatch {
    /// `data` with the patch applied.
    ///
    /// The ARES snapshot is kept only while name, IČO, DIČ and address stay
    /// as ARES returned them: once any of them is changed by hand, the
    /// snapshot no longer backs the stored identity and is dropped, so it
    /// is never mistaken for evidence of data it does not contain.
    pub fn apply(self, mut data: ContactData) -> ContactData {
        let before = (
            data.name.clone(),
            data.ico.clone(),
            data.dic.clone(),
            data.address.clone(),
        );
        if let Some(name) = self.name {
            data.name = name;
        }
        if let Some(ico) = self.ico {
            data.ico = Some(ico);
        }
        if let Some(dic) = self.dic {
            data.dic = Some(dic);
        }
        if let Some(address) = self.address {
            data.address = address.apply(data.address);
        }
        if let Some(email) = self.email {
            data.email = Some(email);
        }
        if let Some(days) = self.default_due_days {
            data.default_due_days = Some(days);
        }
        if let Some(language) = self.language {
            data.language = language;
        }
        let data = data.normalized();
        let identity_changed = before
            != (
                data.name.clone(),
                data.ico.clone(),
                data.dic.clone(),
                data.address.clone(),
            );
        if identity_changed {
            ContactData {
                ares_snapshot: None,
                ares_fetched_at: None,
                ..data
            }
        } else {
            data
        }
    }
}

impl AddressPatch {
    fn apply(self, mut address: Address) -> Address {
        if let Some(street) = self.street {
            address.street = street;
        }
        if let Some(city) = self.city {
            address.city = city;
        }
        if let Some(postal_code) = self.postal_code {
            address.postal_code = postal_code;
        }
        if let Some(country) = self.country {
            address.country = country;
        }
        address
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
