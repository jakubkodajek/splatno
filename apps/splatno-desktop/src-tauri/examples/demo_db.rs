//! Creates a database with a made-up demo profile, contacts and invoices,
//! for trying the app and for screenshots without real data:
//!
//! ```sh
//! cargo run -p splatno-desktop --example demo_db -- /tmp/splatno-demo.db
//! SPLATNO_DB=/tmp/splatno-demo.db npm run tauri dev
//! ```
//!
//! The IČO values pass the checksum but belong to no one; account numbers
//! are fictional.
//!
//! Optional arguments for screenshots: a date to use as today
//! (`YYYY-MM-DD`, default the real date) and `main` to seed the watchdog
//! with a main activity, the health minimum and saved advances instead of
//! the default secondary activity of a student:
//! `demo_db /tmp/demo-2027.db 2027-10-15 main`.

use std::path::PathBuf;
use std::str::FromStr;

use chrono::{Datelike, Days, Local, NaiveDate};
use rust_decimal::Decimal;
use splatno_core::Database;
use splatno_core::domain::actor::Actor;
use splatno_core::domain::address::Address;
use splatno_core::domain::contact::ContactData;
use splatno_core::domain::invoice::{DraftInput, LineInput};
use splatno_core::domain::obligations::{Activity, ObligationSettings};
use splatno_core::domain::profile::{NewBankAccount, Profile};
use splatno_core::domain::tag::{TagColor, TagData, TagIcon};
use splatno_core::money::{Amount, Currency};
use splatno_core::service;

type AnyResult<T> = Result<T, Box<dyn std::error::Error>>;

fn main() -> AnyResult<()> {
    let mut args = std::env::args_os().skip(1);
    let usage = "usage: demo_db <path> [YYYY-MM-DD] [main]";
    let path = args.next().map(PathBuf::from).ok_or(usage)?;
    let today = match args.next() {
        Some(day) => NaiveDate::from_str(&day.to_string_lossy())?,
        None => Local::now().date_naive(),
    };
    let main_activity = match args.next() {
        Some(variant) if variant == "main" => true,
        Some(_) => return Err(usage.into()),
        None => false,
    };
    if path.exists() {
        return Err(format!("{} exists; pick a new path", path.display()).into());
    }
    let mut db = Database::open(&path)?;
    let gui = Actor::Gui;

    service::profile::save_profile(
        &mut db,
        gui,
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
        gui,
        NewBankAccount {
            label: "Hlavní".into(),
            account_number: "1000000005".into(),
            bank_code: "2010".into(),
            iban: None,
            currency: Currency::Czk,
            is_default: true,
        },
    )?;

    let client = service::contacts::create_contact(
        &mut db,
        gui,
        ContactData {
            name: "Odběratel Software s.r.o.".into(),
            ico: Some("00000078".into()),
            address: address("Testovací 5", "Praha", "110 00"),
            default_due_days: Some(14),
            // Made-up client rules: 14 days from delivery, last month's
            // invoice by the 5th, 4 Kč per km.
            due_from_delivery: true,
            send_by_day: Some(5),
            mileage_rate: Some(Amount::from_minor(400)),
            ..ContactData::default()
        },
    )?;
    let other = service::contacts::create_contact(
        &mut db,
        gui,
        ContactData {
            name: "Druhý klient a.s.".into(),
            ico: Some("00000116".into()),
            address: address("Vzorová 1", "Ostrava", "702 00"),
            ..ContactData::default()
        },
    )?;

    let tag = |db: &mut Database, name: &str, icon: TagIcon, color: TagColor| {
        let data = TagData {
            name: name.into(),
            icon,
            color,
        };
        service::tags::create_tag(db, gui, data)
    };
    let software = tag(
        &mut db,
        "Odběratel Software",
        TagIcon::Buildings,
        TagColor::Teal,
    )?;
    let backend = tag(&mut db, "Backend", TagIcon::Code, TagColor::Violet)?;
    let consulting = tag(&mut db, "Konzultace", TagIcon::Coffee, TagColor::Amber)?;

    let work = |hours: &str, price: &str| -> AnyResult<Vec<LineInput>> {
        Ok(vec![LineInput {
            description: "Vývoj software".into(),
            quantity: Decimal::from_str(hours)?,
            unit: "h".into(),
            unit_price: price.parse::<Amount>()?,
            vat_rate: None,
        }])
    };

    // Watchdog settings: by default a secondary activity next to studies,
    // started at the beginning of last year, so the Hlídač screen has
    // something to show; with `main` a main activity paying the 2027
    // minimum advances.
    let last_year_start = NaiveDate::from_ymd_opt(today.year() - 1, 1, 1).ok_or("date")?;
    let obligations = if main_activity {
        ObligationSettings {
            social_advance: Some(Amount::from_minor(528_100)),
            health_advance: Some(Amount::from_minor(348_800)),
            last_tax: Some(Amount::from_minor(1_250_000)),
            ..ObligationSettings::default()
        }
    } else {
        ObligationSettings {
            activity: Activity::Secondary,
            health_minimum: false,
            student: true,
            started_on: Some(last_year_start),
            ..ObligationSettings::default()
        }
    };
    service::settings::save_obligation_settings(&mut db, gui, obligations)?;

    // One small paid invoice last year: income below the decisive amount
    // (rozhodná částka), unlike this year's.
    let issued_on = NaiveDate::from_ymd_opt(today.year() - 1, 6, 15).ok_or("date")?;
    let draft = service::invoices::create_draft(
        &mut db,
        gui,
        DraftInput {
            contact_id: Some(client.id),
            lines: work("60", "950")?,
            ..DraftInput::default()
        },
        issued_on,
    )?;
    let invoice = service::issuing::issue_invoice(&mut db, gui, draft.id, issued_on)?;
    let paid_on = issued_on.checked_add_days(Days::new(10)).ok_or("date")?;
    service::invoices::mark_paid(&mut db, gui, invoice.id, paid_on)?;

    // Three issued months for the main client: paid, paid, overdue.
    for (months_back, paid) in [(3u64, true), (2, true), (1, false)] {
        let issued_on = today
            .checked_sub_days(Days::new(30 * months_back))
            .ok_or("date")?;
        let draft = service::invoices::create_draft(
            &mut db,
            gui,
            DraftInput {
                contact_id: Some(client.id),
                lines: work("160", "950")?,
                ..DraftInput::default()
            },
            issued_on,
        )?;
        let invoice = service::issuing::issue_invoice(&mut db, gui, draft.id, issued_on)?;
        // The overdue one shows the most tags an invoice can carry (three).
        let tag_ids = if paid {
            vec![software.id, backend.id]
        } else {
            vec![software.id, backend.id, consulting.id]
        };
        service::tags::set_invoice_tags(&mut db, gui, invoice.id, &tag_ids)?;
        let delivered_on = issued_on
            .checked_add_days(Days::new(3))
            .ok_or("date")?
            .min(today);
        service::invoices::mark_delivered(&mut db, gui, invoice.id, delivered_on, today)?;
        if paid {
            let paid_on = issued_on.checked_add_days(Days::new(10)).ok_or("date")?;
            service::invoices::mark_paid(&mut db, gui, invoice.id, paid_on)?;
        }
    }

    // A draft prepared by an AI client, waiting for approval.
    let draft = service::invoices::create_draft(
        &mut db,
        Actor::Mcp,
        DraftInput {
            contact_id: Some(other.id),
            note: "Konzultace podle objednávky 42.".into(),
            lines: work("6", "1200")?,
            ..DraftInput::default()
        },
        today,
    )?;
    service::tags::set_invoice_tags(&mut db, gui, draft.id, &[consulting.id])?;
    service::approvals::request_issue(&mut db, Actor::Mcp, draft.id, today)?;

    eprintln!("demo database written to {}", path.display());
    Ok(())
}

fn address(street: &str, city: &str, postal_code: &str) -> Address {
    Address {
        street: street.into(),
        city: city.into(),
        postal_code: postal_code.into(),
        country: "CZ".into(),
    }
}
