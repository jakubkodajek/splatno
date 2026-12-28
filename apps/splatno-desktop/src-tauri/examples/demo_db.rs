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

use chrono::{DateTime, Datelike, Days, Local, NaiveDate, NaiveTime, Utc};
use rust_decimal::Decimal;
use splatno_core::Database;
use splatno_core::bank::fio::FioRequest;
use splatno_core::bank::{MemorySecretStore, Reply, Transport, TransportFailure};
use splatno_core::domain::actor::Actor;
use splatno_core::domain::address::Address;
use splatno_core::domain::bank_movement::BankProvider;
use splatno_core::domain::contact::ContactData;
use splatno_core::domain::invoice::{DraftInput, Invoice, LineInput};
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
    let account_id = service::profile::add_bank_account(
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
    service::invoices::mark_paid(&mut db, gui, invoice.id, paid_on, today)?;

    // Three issued months for the main client: paid, paid, overdue.
    let mut months = Vec::new();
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
            service::invoices::mark_paid(&mut db, gui, invoice.id, paid_on, today)?;
        }
        months.push(invoice);
    }

    // Not due yet; the demo bank account holds a payment of another amount.
    let issued_on = today.checked_sub_days(Days::new(5)).ok_or("date")?;
    let draft = service::invoices::create_draft(
        &mut db,
        gui,
        DraftInput {
            contact_id: Some(other.id),
            lines: work("40", "1200")?,
            ..DraftInput::default()
        },
        issued_on,
    )?;
    let part_paid = service::issuing::issue_invoice(&mut db, gui, draft.id, issued_on)?;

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

    seed_bank(&mut db, account_id, today, &months, &part_paid)?;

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

/// Answers every request with one made-up statement.
struct DemoBank(String);

impl Transport for DemoBank {
    fn get(&self, _request: &FioRequest) -> Result<Reply, TransportFailure> {
        Ok(Reply {
            status: 200,
            body: self.0.clone().into_bytes(),
        })
    }
}

/// One movement of the made-up statement; `order` ties a reversal to its
/// payment. The counterparty account fails the checksum on purpose.
struct DemoMovement<'a> {
    id: u32,
    order: u32,
    days_ago: u64,
    amount: Amount,
    vs: Option<&'a str>,
    name: &'a str,
    message: &'a str,
}

/// Connects the demo account to a fake bank and downloads one movement for
/// each state the Platby screen can show. The token goes to memory, not to
/// the real keychain, so the app itself will ask for one.
fn seed_bank(
    db: &mut Database,
    account_id: i64,
    today: NaiveDate,
    months: &[Invoice],
    part_paid: &Invoice,
) -> AnyResult<()> {
    let [linked, paid_by_hand, open] = months else {
        return Err("three months expected".into());
    };
    let gui = Actor::Gui;
    let amount = |minor: i64| Amount::from_minor(minor);
    let from_customer = |id, days_ago, invoice: &'_ Invoice, amount| -> AnyResult<String> {
        demo_movement(
            today,
            &DemoMovement {
                id,
                order: id,
                days_ago,
                amount,
                vs: invoice.variable_symbol.as_deref(),
                name: invoice.customer.as_ref().map_or("", |c| c.name.as_str()),
                message: "Platba faktury",
            },
        )
    };
    let other = |id, order, days_ago, minor, name, message| {
        demo_movement(
            today,
            &DemoMovement {
                id,
                order,
                days_ago,
                amount: amount(minor),
                vs: None,
                name,
                message,
            },
        )
    };
    let movements = [
        from_customer(1001, 80, linked, linked.totals.total)?,
        from_customer(1002, 50, paid_by_hand, paid_by_hand.totals.total)?,
        from_customer(1003, 1, open, open.totals.total)?,
        from_customer(1004, 2, part_paid, amount(3_000_000))?,
        other(1005, 1005, 7, 50_000, "Eva Ukázková", "Za vstupenky")?,
        other(1006, 1006, 12, 100_000, "Petr Vzorový", "Omylem")?,
        other(1007, 1006, 11, -100_000, "Petr Vzorový", "Omylem")?,
        other(1008, 1008, 20, 125, "Demo banka", "Připsaný úrok")?,
    ];
    let bank = DemoBank(format!(
        concat!(
            r#"{{"accountStatement":{{"info":{{"accountId":"1000000005","bankId":"2010","#,
            r#""currency":"CZK","iban":"CZ8920100000001000000005"}},"#,
            r#""transactionList":{{"transaction":[{}]}}}}}}"#
        ),
        movements.join(",")
    ));

    let now: DateTime<Utc> = today
        .and_time(NaiveTime::from_hms_opt(8, 0, 0).ok_or("time")?)
        .and_utc();
    let secrets = MemorySecretStore::new();
    let token: String = "FakeToken".chars().cycle().take(64).collect();
    service::bank::set_provider(db, gui, account_id, BankProvider::Fio, &secrets)?;
    service::bank::save_token(db, gui, account_id, &token, &secrets)?;
    service::bank::sync(db, gui, account_id, &secrets, &bank, &|| now)?;

    let overview = service::bank::overview(db, gui)?;
    for suggestion in &overview.suggestions {
        for candidate in &suggestion.candidates {
            if candidate.invoice_id == linked.id {
                let movement_id = suggestion.movement.id;
                service::bank::confirm_payment(
                    db,
                    gui,
                    movement_id,
                    linked.id,
                    candidate.kind,
                    &candidate.reasons,
                    today,
                )?;
            }
        }
    }
    let interest: Vec<i64> = overview
        .unmatched
        .iter()
        .filter(|item| item.movement.amount == amount(125))
        .map(|item| item.movement.id)
        .collect();
    service::bank::set_dismissed(db, gui, &interest, true)?;
    Ok(())
}

/// The movement in the shape of the Fio document (docs/bank-sync.md).
fn demo_movement(today: NaiveDate, m: &DemoMovement<'_>) -> AnyResult<String> {
    let day = today
        .checked_sub_days(Days::new(m.days_ago))
        .ok_or("date")?;
    let text = |value: &str| serde_json::json!({ "value": value });
    let kind = if m.amount.minor() < 0 {
        "Platba převodem uvnitř banky"
    } else {
        "Příjem převodem uvnitř banky"
    };
    // The amount goes in as a number written from the exact decimal text.
    let amount: serde_json::Number = serde_json::from_str(&m.amount.to_string())?;
    let movement = serde_json::json!({
        "column22": { "value": m.id },
        "column17": { "value": m.order },
        "column0": text(&format!("{day}+0000")),
        "column1": { "value": amount },
        "column14": text("CZK"),
        "column2": text("1234567890"),
        "column3": text("9999"),
        "column5": m.vs.map(text),
        "column8": text(kind),
        "column10": text(m.name),
        "column16": text(m.message),
    });
    Ok(movement.to_string())
}
