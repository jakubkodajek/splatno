//! ARES, the Czech public business register (F2).
//!
//! `GET {BASE_URL}/ekonomicke-subjekty/{ico}` returns one economic subject as
//! JSON; the API is public and needs no key (ARES REST API v3,
//! <https://ares.gov.cz/ekonomicke-subjekty-v-be/rest/v3/api-docs>).
//!
//! Parsing is plain and always compiled, so it is tested without network.
//! The HTTP call needs the `ares-client` feature, which the desktop app (and
//! later the CLI) enables; the core stays free of network code otherwise.

use serde::Deserialize;

use crate::domain::address::Address;
use crate::domain::contact::ContactData;
use crate::domain::tax_ids::{self, IcoCheck};
use crate::error::{Issue, IssueCode};

pub const BASE_URL: &str = "https://ares.gov.cz/ekonomicke-subjekty-v-be/rest";

/// Why a lookup failed. Each variant maps to a stable code for the GUI.
#[derive(Debug, thiserror::Error)]
pub enum AresError {
    /// The IČO is malformed; no request was sent.
    #[error("invalid IČO")]
    InvalidIco(Issue),
    /// ARES has no subject with this IČO.
    #[error("not found in ARES")]
    NotFound,
    /// Network failure, timeout or an unexpected status.
    #[error("ARES unavailable: {0}")]
    Unavailable(String),
    /// ARES answered with JSON Splatno does not understand.
    #[error("unexpected ARES response: {0}")]
    BadResponse(String),
}

impl AresError {
    pub fn code(&self) -> &'static str {
        match self {
            AresError::InvalidIco(_) => "validation_failed",
            AresError::NotFound => "ares_not_found",
            AresError::Unavailable(_) => "ares_unavailable",
            AresError::BadResponse(_) => "ares_bad_response",
        }
    }
}

/// The parts of an ARES subject that Splatno uses. Field names follow the
/// API's `EkonomickySubjekt` and `AdresaArs` schemas.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Subject {
    ico: String,
    obchodni_jmeno: String,
    #[serde(default)]
    dic: Option<String>,
    #[serde(default)]
    sidlo: Option<Seat>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Seat {
    kod_statu: Option<String>,
    nazev_obce: Option<String>,
    nazev_casti_obce: Option<String>,
    nazev_ulice: Option<String>,
    cislo_domovni: Option<u32>,
    cislo_orientacni: Option<u32>,
    cislo_orientacni_pismeno: Option<String>,
    psc: Option<u32>,
    /// The whole address as one line; the only part some records may have.
    textova_adresa: Option<String>,
}

impl Seat {
    /// "Ulice 12/3a", or "Část obce 12" for addresses without a street. A
    /// seat with no parts gives its one-line address, for the user to split.
    fn street_line(&self) -> String {
        let name = self
            .nazev_ulice
            .as_deref()
            .or(self.nazev_casti_obce.as_deref())
            .or(self.nazev_obce.as_deref())
            .unwrap_or_default();
        let mut number = self
            .cislo_domovni
            .map(|n| n.to_string())
            .unwrap_or_default();
        if let Some(orientation) = self.cislo_orientacni {
            if !number.is_empty() {
                number.push('/');
            }
            number.push_str(&orientation.to_string());
            number.push_str(self.cislo_orientacni_pismeno.as_deref().unwrap_or_default());
        }
        if name.is_empty() {
            return self.textova_adresa.clone().unwrap_or_default();
        }
        [name, number.as_str()]
            .iter()
            .filter(|part| !part.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// Czech postal codes are written "110 00".
    fn postal_code(&self) -> String {
        match self.psc {
            Some(psc) => {
                let digits = format!("{psc:05}");
                format!("{} {}", &digits[..3], &digits[3..])
            }
            None => String::new(),
        }
    }
}

/// Checks the IČO before it goes into a URL: exactly 8 digits with a valid
/// checksum, after removing spaces.
pub fn checked_ico(raw: &str) -> Result<String, AresError> {
    let ico = tax_ids::normalize(raw);
    match tax_ids::check_ico(&ico) {
        IcoCheck::Valid => Ok(ico),
        IcoCheck::BadFormat => Err(AresError::InvalidIco(Issue::new(
            IssueCode::InvalidFormat,
            "contact.ico",
        ))),
        IcoCheck::BadChecksum => Err(AresError::InvalidIco(Issue::new(
            IssueCode::InvalidChecksum,
            "contact.ico",
        ))),
    }
}

/// Turns an ARES response into contact data with the raw response kept as
/// the snapshot. `fetched_at` is when the response arrived. A response for
/// another IČO than `requested_ico` is refused, so a wrong or tampered answer
/// never fills in someone else's company.
pub fn parse_subject(
    json: serde_json::Value,
    requested_ico: &str,
    fetched_at: chrono::DateTime<chrono::Utc>,
) -> Result<ContactData, AresError> {
    let subject: Subject =
        serde_json::from_value(json.clone()).map_err(|e| AresError::BadResponse(e.to_string()))?;
    if tax_ids::normalize(&subject.ico) != requested_ico {
        return Err(AresError::BadResponse(format!(
            "response is for IČO {}, not {requested_ico}",
            subject.ico
        )));
    }
    let seat = subject.sidlo.unwrap_or_default();
    Ok(ContactData {
        name: subject.obchodni_jmeno,
        ico: Some(subject.ico),
        dic: subject.dic,
        address: Address {
            street: seat.street_line(),
            city: seat.nazev_obce.clone().unwrap_or_default(),
            postal_code: seat.postal_code(),
            country: alpha2_country(seat.kod_statu.as_deref()),
        },
        ares_snapshot: Some(json),
        ares_fetched_at: Some(fetched_at),
        ..ContactData::default()
    }
    .normalized())
}

/// ARES uses ISO alpha-2 codes such as "CZ"; anything else falls back to CZ,
/// since every subject in the register has its seat in Czechia or is a
/// foreign person with a Czech branch.
fn alpha2_country(code: Option<&str>) -> String {
    match code {
        Some(code) if code.len() == 2 && code.chars().all(|c| c.is_ascii_alphabetic()) => {
            code.to_ascii_uppercase()
        }
        _ => "CZ".to_owned(),
    }
}

/// Looks up a subject by IČO over HTTPS. Blocking; call it off the UI thread.
#[cfg(feature = "ares-client")]
pub fn fetch(raw_ico: &str) -> Result<ContactData, AresError> {
    use std::time::Duration;

    let ico = checked_ico(raw_ico)?;
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(10)))
        .user_agent(concat!("splatno/", env!("CARGO_PKG_VERSION")))
        .build()
        .into();
    let url = format!("{BASE_URL}/ekonomicke-subjekty/{ico}");
    let mut response = match agent.get(&url).header("Accept", "application/json").call() {
        Ok(response) => response,
        Err(ureq::Error::StatusCode(404)) => return Err(AresError::NotFound),
        Err(error) => return Err(AresError::Unavailable(error.to_string())),
    };
    let json: serde_json::Value = response
        .body_mut()
        .read_json()
        .map_err(|e| AresError::BadResponse(e.to_string()))?;
    parse_subject(json, &ico, chrono::Utc::now())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // A made-up subject in the shape of an ARES v3 response.
    fn demo_response() -> serde_json::Value {
        json!({
            "ico": "12345679",
            "obchodniJmeno": "Demo Software s.r.o.",
            "dic": "CZ12345679",
            "sidlo": {
                "kodStatu": "CZ",
                "nazevStatu": "Česká republika",
                "nazevObce": "Praha",
                "nazevCastiObce": "Nové Město",
                "nazevUlice": "Ukázková",
                "cisloDomovni": 1234,
                "cisloOrientacni": 5,
                "cisloOrientacniPismeno": "a",
                "psc": 11000,
                "textovaAdresa": "Ukázková 1234/5a, Nové Město, 11000 Praha 1"
            },
            "pravniForma": "112"
        })
    }

    #[test]
    fn parses_subject_into_contact() {
        let at = chrono::DateTime::UNIX_EPOCH;
        let contact = parse_subject(demo_response(), "12345679", at).expect("parses");
        assert_eq!(contact.name, "Demo Software s.r.o.");
        assert_eq!(contact.ico.as_deref(), Some("12345679"));
        assert_eq!(contact.dic.as_deref(), Some("CZ12345679"));
        assert_eq!(contact.address.street, "Ukázková 1234/5a");
        assert_eq!(contact.address.city, "Praha");
        assert_eq!(contact.address.postal_code, "110 00");
        assert_eq!(contact.address.country, "CZ");
        assert_eq!(contact.ares_fetched_at, Some(at));
        assert!(contact.validate().is_empty());
    }

    #[test]
    fn address_without_street_uses_part_of_town() {
        let mut response = demo_response();
        response["sidlo"]["nazevUlice"] = serde_json::Value::Null;
        response["sidlo"]["cisloOrientacni"] = serde_json::Value::Null;
        let contact = parse_subject(response, "12345679", chrono::Utc::now()).expect("parses");
        assert_eq!(contact.address.street, "Nové Město 1234");
    }

    #[test]
    fn missing_address_parts_leave_no_debris() {
        let mut response = demo_response();
        response["sidlo"]["cisloDomovni"] = serde_json::Value::Null;
        let contact = parse_subject(response, "12345679", chrono::Utc::now()).expect("parses");
        assert_eq!(contact.address.street, "Ukázková 5a");

        let mut response = demo_response();
        response["sidlo"] = json!({ "textovaAdresa": "Ukázková 5, Praha" });
        let contact = parse_subject(response, "12345679", chrono::Utc::now()).expect("parses");
        assert_eq!(contact.address.street, "Ukázková 5, Praha");
        assert_eq!(contact.address.city, "");
    }

    #[test]
    fn rejects_bad_ico_before_any_request() {
        assert!(matches!(checked_ico("1234"), Err(AresError::InvalidIco(_))));
        assert!(matches!(
            checked_ico("12345678"),
            Err(AresError::InvalidIco(_))
        ));
        assert!(matches!(checked_ico("../x"), Err(AresError::InvalidIco(_))));
        assert_eq!(checked_ico("123 456 79").ok().as_deref(), Some("12345679"));
    }

    #[test]
    fn missing_name_is_a_bad_response() {
        let result = parse_subject(json!({ "ico": "12345679" }), "12345679", chrono::Utc::now());
        assert!(matches!(result, Err(AresError::BadResponse(_))));
    }

    #[test]
    fn response_for_another_ico_is_refused() {
        let result = parse_subject(demo_response(), "00000078", chrono::Utc::now());
        assert!(matches!(result, Err(AresError::BadResponse(_))));
    }
}
