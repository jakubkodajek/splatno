//! Shared fixtures. All data is a generated demo profile: the IČO values pass
//! the checksum but are made up, and the account number passes the ČNB checksum but is fictional.

#![allow(dead_code)] // each test binary uses a different subset

pub mod bank;

use chrono::NaiveDate;
use rust_decimal_macros::dec;
use splatno_core::Database;
use splatno_core::domain::actor::Actor;
use splatno_core::domain::address::Address;
use splatno_core::domain::contact::{Contact, ContactData};
use splatno_core::domain::invoice::{DraftInput, Invoice, LineInput};
use splatno_core::domain::profile::{NewBankAccount, Profile};
use splatno_core::money::{Amount, Currency};
use splatno_core::service;

pub const SUPPLIER_ICO: &str = "12345679";
pub const CUSTOMER_ICO: &str = "00000078";

pub fn date(y: i32, m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).expect("valid date")
}

pub fn today() -> NaiveDate {
    date(2026, 11, 2)
}

pub fn address(country: &str) -> Address {
    Address {
        street: "Demo 1".into(),
        city: "Praha".into(),
        postal_code: "110 00".into(),
        country: country.into(),
    }
}

pub fn demo_profile() -> Profile {
    Profile {
        name: "Jan Demo".into(),
        address: address("CZ"),
        ico: Some(SUPPLIER_ICO.into()),
        dic: Some(format!("CZ{SUPPLIER_ICO}")),
        registration_note: "Fyzická osoba zapsaná v živnostenském rejstříku.".into(),
        ..Profile::default()
    }
}

pub fn demo_account() -> NewBankAccount {
    NewBankAccount {
        label: "Main".into(),
        account_number: "1000000005".into(),
        bank_code: "2010".into(),
        iban: None,
        currency: Currency::Czk,
        is_default: true,
    }
}

pub fn demo_customer() -> ContactData {
    ContactData {
        name: "Odběratel s.r.o.".into(),
        ico: Some(CUSTOMER_ICO.into()),
        address: address("CZ"),
        ..ContactData::default()
    }
}

pub fn line(description: &str, quantity: rust_decimal::Decimal, price: &str) -> LineInput {
    LineInput {
        description: description.into(),
        quantity,
        unit: "h".into(),
        unit_price: price.parse::<Amount>().expect("valid amount"),
        vat_rate: None,
    }
}

/// A database with a complete non-payer profile, an account and a customer.
pub fn ready_db() -> (Database, Contact) {
    setup(Database::open_in_memory().expect("open"))
}

/// Like [`ready_db`], but stored in a file at `path`.
pub fn ready_db_at(path: &std::path::Path) -> (Database, Contact) {
    setup(Database::open(path).expect("open"))
}

fn setup(mut db: Database) -> (Database, Contact) {
    service::profile::save_profile(&mut db, Actor::Gui, demo_profile()).expect("profile");
    service::profile::add_bank_account(&mut db, Actor::Gui, demo_account()).expect("account");
    let customer =
        service::contacts::create_contact(&mut db, Actor::Gui, demo_customer()).expect("contact");
    (db, customer)
}

/// A valid draft for `customer` with two lines totalling 8 500.00.
pub fn demo_draft(db: &mut Database, actor: Actor, customer: &Contact) -> Invoice {
    let input = DraftInput {
        contact_id: Some(customer.id),
        lines: vec![
            line("Vývoj", dec!(10), "800"),
            line("Konzultace", dec!(1.5), "333.33"),
        ],
        ..DraftInput::default()
    };
    service::invoices::create_draft(db, actor, input, today()).expect("draft")
}
