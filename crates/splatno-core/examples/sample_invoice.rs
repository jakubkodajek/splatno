//! Writes a sample invoice PDF from a fictional demo profile, for checking
//! the template after editing `src/output/pdf/invoice.typ`.
//!
//! ```text
//! cargo run -p splatno-core --example sample_invoice -- sample.pdf [cs|en] [design.json]
//! ```
//!
//! With a design file, the demo customer gets that design (see
//! `docs/invoice-designs.md`), which is a quick way to try one out.

use std::path::PathBuf;

use chrono::NaiveDate;
use rust_decimal::Decimal;
use splatno_core::domain::actor::Actor;
use splatno_core::domain::address::Address;
use splatno_core::domain::contact::ContactData;
use splatno_core::domain::invoice::{DraftInput, LineInput};
use splatno_core::domain::language::Language;
use splatno_core::domain::profile::{NewBankAccount, Profile};
use splatno_core::money::{Amount, Currency};
use splatno_core::{Database, Result, service};

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let out = PathBuf::from(args.next().unwrap_or_else(|| "sample.pdf".into()));
    let language = match args.next().as_deref() {
        Some("en") => Language::English,
        _ => Language::Czech,
    };
    let design_file = args.next().map(PathBuf::from);
    let today = NaiveDate::from_ymd_opt(2026, 11, 2).unwrap_or_default();

    let mut db = Database::open_in_memory()?;
    let address = |street: &str, city: &str, postal_code: &str| Address {
        street: street.into(),
        city: city.into(),
        postal_code: postal_code.into(),
        country: "CZ".into(),
    };
    service::profile::save_profile(
        &mut db,
        Actor::Gui,
        Profile {
            name: "Jan Demo".into(),
            address: address("Ukázková 12", "Brno", "602 00"),
            ico: Some("12345679".into()),
            registration_note: "Fyzická osoba zapsaná v živnostenském rejstříku.".into(),
            email: Some("jan@example.com".into()),
            ..Profile::default()
        },
    )?;
    service::profile::add_bank_account(
        &mut db,
        Actor::Gui,
        NewBankAccount {
            label: "Main".into(),
            account_number: "1000000005".into(),
            bank_code: "2010".into(),
            iban: None,
            currency: Currency::Czk,
            is_default: true,
        },
    )?;
    let customer = service::contacts::create_contact(
        &mut db,
        Actor::Gui,
        ContactData {
            name: "Odběratel s.r.o.".into(),
            ico: Some("00000078".into()),
            dic: Some("CZ00000078".into()),
            address: address("Firemní 1", "Praha 1", "110 00"),
            language,
            ..ContactData::default()
        },
    )?;
    if let Some(path) = design_file {
        let imported = service::designs::import_design(&mut db, Actor::Gui, &std::fs::read(path)?)?;
        service::designs::set_contact_design(&mut db, Actor::Gui, customer.id, Some(imported.id))?;
    }
    let line = |description: &str, quantity: Decimal, unit: &str, price: i64| LineInput {
        description: description.into(),
        quantity,
        unit: unit.into(),
        unit_price: Amount::from_minor(price),
        vat_rate: None,
    };
    let draft = service::invoices::create_draft(
        &mut db,
        Actor::Gui,
        DraftInput {
            contact_id: Some(customer.id),
            note: "Děkuji za spolupráci.".into(),
            lines: vec![
                line(
                    "Vývoj software – říjen 2026",
                    Decimal::from(160),
                    "h",
                    75_000,
                ),
                line("Konzultace architektury", Decimal::new(25, 1), "h", 90_000),
            ],
            ..DraftInput::default()
        },
        today,
    )?;
    let invoice = service::issuing::issue_invoice(&mut db, Actor::Gui, draft.id, today)?;
    service::documents::export_pdf(&mut db, Actor::Gui, invoice.id, &out, true)?;
    eprintln!("wrote {}", out.display());
    Ok(())
}
