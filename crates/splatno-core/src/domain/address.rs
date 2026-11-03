//! Postal address shared by the profile, contacts and invoice snapshots.

use serde::{Deserialize, Serialize};

/// A postal address. `country` is an ISO 3166-1 alpha-2 code such as `CZ`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Address {
    pub street: String,
    pub city: String,
    pub postal_code: String,
    pub country: String,
}

impl Default for Address {
    fn default() -> Self {
        Address {
            street: String::new(),
            city: String::new(),
            postal_code: String::new(),
            country: "CZ".to_owned(),
        }
    }
}

impl Address {
    /// True when street, city, postal code and country are all filled.
    pub fn is_complete(&self) -> bool {
        [&self.street, &self.city, &self.postal_code, &self.country]
            .iter()
            .all(|part| !part.trim().is_empty())
    }

    /// True when the country code has the expected shape (two letters).
    pub fn has_valid_country(&self) -> bool {
        self.country.len() == 2 && self.country.chars().all(|c| c.is_ascii_uppercase())
    }

    /// Trims every part and upper-cases the country code.
    pub fn normalized(mut self) -> Self {
        self.street = self.street.trim().to_owned();
        self.city = self.city.trim().to_owned();
        self.postal_code = self.postal_code.trim().to_owned();
        self.country = self.country.trim().to_ascii_uppercase();
        self
    }
}
