//! Issuing: numbering, snapshots, totals and one case per row of the spec's
//! legal-fields table.

mod common;

use common::*;
use rust_decimal_macros::dec;
use splatno_core::domain::actor::Actor;
use splatno_core::domain::contact::ContactData;
use splatno_core::domain::invoice::{ClearableField, DraftInput, DraftPatch, InvoiceStatus};
use splatno_core::domain::profile::{Profile, VatModeChange};
use splatno_core::domain::totals;
use splatno_core::domain::vat::{VatMode, VatRate};
use splatno_core::error::{Issue, IssueCode};
use splatno_core::money::Amount;
use splatno_core::{Database, Error, db, service};

fn issue(
    db: &mut Database,
    id: uuid::Uuid,
) -> Result<splatno_core::domain::invoice::Invoice, Error> {
    service::issuing::issue_invoice(db, Actor::Gui, id, today())
}

/// Issues a fresh draft and returns the issue codes it was refused with.
fn issue_errors(
    db: &mut Database,
    customer: &splatno_core::domain::contact::Contact,
) -> Vec<Issue> {
    let draft = demo_draft(db, Actor::Gui, customer);
    match issue(db, draft.id) {
        Ok(_) => Vec::new(),
        Err(err) => err.issues().to_vec(),
    }
}

fn with_profile(db: &mut Database, edit: impl FnOnce(&mut Profile)) {
    let mut profile = demo_profile();
    edit(&mut profile);
    service::profile::save_profile(db, Actor::Gui, profile).expect("save profile");
}

fn set_mode(db: &mut Database, mode: VatMode) {
    service::profile::set_vat_mode(
        db,
        Actor::Gui,
        VatModeChange {
            mode,
            effective_from: date(2026, 1, 1),
        },
    )
    .expect("mode");
}

#[test]
fn issues_non_payer_invoice() {
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    assert_eq!(draft.totals.total, Amount::from_minor(850_000));

    let invoice = issue(&mut db, draft.id).expect("issue");
    assert_eq!(invoice.status, InvoiceStatus::Issued);
    assert_eq!(invoice.number.as_deref(), Some("20260001"));
    assert_eq!(invoice.variable_symbol.as_deref(), Some("20260001"));
    assert_eq!(invoice.issue_date, Some(today()));
    assert_eq!(invoice.taxable_supply_date, Some(today()));
    assert_eq!(invoice.due_date, Some(date(2026, 11, 16)));

    let supplier = invoice.supplier.as_ref().expect("supplier snapshot");
    assert_eq!(supplier.vat_mode, VatMode::NonPayer);
    assert_eq!(supplier.dic, None, "non-payer never prints DIČ");
    assert_eq!(supplier.bank_account.account_number, "1000000005");
    assert_eq!(
        invoice.customer.as_ref().map(|c| c.name.as_str()),
        Some("Odběratel s.r.o.")
    );

    // Stored state matches what was returned, and totals match the lines.
    let stored = db::invoices::get(db.conn(), draft.id)
        .expect("get")
        .expect("exists");
    assert_eq!(stored, invoice);
    let recomputed = totals::compute(&stored.lines).expect("totals").stored;
    assert_eq!(stored.totals, recomputed);

    let audit = db::audit::for_entity(db.conn(), "invoice", &draft.id.to_string()).expect("audit");
    let actions: Vec<_> = audit.iter().map(|e| e.action.as_str()).collect();
    assert_eq!(actions, ["create_draft", "issue"]);
}

#[test]
fn snapshot_does_not_follow_later_contact_changes() {
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    issue(&mut db, draft.id).expect("issue");
    let renamed = ContactData {
        name: "Nový název".into(),
        ..customer.data.clone()
    };
    service::contacts::update_contact(&mut db, Actor::Gui, customer.id, renamed).expect("update");
    let stored = db::invoices::get(db.conn(), draft.id)
        .expect("get")
        .expect("exists");
    assert_eq!(
        stored.customer.map(|c| c.name),
        Some("Odběratel s.r.o.".into())
    );
}

#[test]
fn numbers_are_sequential_and_gap_free() {
    let (mut db, customer) = ready_db();
    let first = demo_draft(&mut db, Actor::Gui, &customer);
    issue(&mut db, first.id).expect("first");

    // A failed issue must not consume a number.
    let broken = service::invoices::create_draft(
        &mut db,
        Actor::Gui,
        DraftInput {
            contact_id: Some(customer.id),
            ..DraftInput::default()
        },
        today(),
    )
    .expect("empty draft");
    assert!(issue(&mut db, broken.id).is_err());

    let second = demo_draft(&mut db, Actor::Gui, &customer);
    let second = issue(&mut db, second.id).expect("second");
    assert_eq!(second.number.as_deref(), Some("20260002"));
}

#[test]
fn new_year_restarts_the_counter() {
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    issue(&mut db, draft.id).expect("2026");
    let next = demo_draft(&mut db, Actor::Gui, &customer);
    let patch = DraftPatch {
        issue_date: Some(date(2027, 1, 4)),
        ..DraftPatch::default()
    };
    service::invoices::update_draft(&mut db, Actor::Gui, next.id, patch, today()).expect("patch");
    let issued = issue(&mut db, next.id).expect("2027");
    assert_eq!(issued.number.as_deref(), Some("20270001"));
}

/// Patches a draft of `customer` that has both dates and 60 due days set.
fn patch_dated_draft(
    db: &mut Database,
    customer: &splatno_core::domain::contact::Contact,
    patch: DraftPatch,
) -> splatno_core::domain::invoice::Invoice {
    let draft = demo_draft(db, Actor::Gui, customer);
    let dated = DraftPatch {
        issue_date: Some(date(2026, 10, 1)),
        taxable_supply_date: Some(date(2026, 9, 30)),
        due_days: Some(60),
        ..DraftPatch::default()
    };
    service::invoices::update_draft(db, Actor::Gui, draft.id, dated, today()).expect("dated");
    service::invoices::update_draft(db, Actor::Gui, draft.id, patch, today()).expect("patch")
}

#[test]
fn cleared_dates_are_issued_as_the_day_of_issue() {
    let (mut db, customer) = ready_db();
    let patch = DraftPatch {
        clear: vec![ClearableField::IssueDate, ClearableField::TaxableSupplyDate],
        ..DraftPatch::default()
    };
    let draft = patch_dated_draft(&mut db, &customer, patch);
    assert_eq!((draft.issue_date, draft.taxable_supply_date), (None, None));
    assert_eq!(draft.due_days, 60, "not named, so unchanged");
    let issued = issue(&mut db, draft.id).expect("issue");
    assert_eq!(issued.issue_date, Some(today()));
    assert_eq!(issued.taxable_supply_date, Some(today()));
}

#[test]
fn cleared_due_days_go_back_to_the_default() {
    let (mut db, customer) = ready_db();
    let patch = DraftPatch {
        clear: vec![ClearableField::DueDays],
        ..DraftPatch::default()
    };
    // The demo customer has no due days of its own; the profile has 14.
    let draft = patch_dated_draft(&mut db, &customer, patch);
    assert_eq!(draft.due_days, 14);
    assert_eq!(draft.issue_date, Some(date(2026, 10, 1)));
}

#[test]
fn cleared_customer_blocks_issuing() {
    let (mut db, customer) = ready_db();
    let patch = DraftPatch {
        clear: vec![ClearableField::ContactId],
        ..DraftPatch::default()
    };
    let draft = patch_dated_draft(&mut db, &customer, patch);
    assert_eq!(draft.contact_id, None);
    let err = issue(&mut db, draft.id).expect_err("no customer");
    assert_eq!(err.issues(), [Issue::new(IssueCode::Required, "customer")]);
}

/// AI clients send `null` for "not given", which must not clear anything.
#[test]
fn null_in_a_json_patch_leaves_the_field() {
    let (mut db, customer) = ready_db();
    let patch: DraftPatch = serde_json::from_value(serde_json::json!({
        "contact_id": null,
        "issue_date": null,
        "taxable_supply_date": null,
        "due_days": null,
    }))
    .expect("patch");
    let draft = patch_dated_draft(&mut db, &customer, patch);
    assert_eq!(draft.contact_id, Some(customer.id));
    assert_eq!(draft.issue_date, Some(date(2026, 10, 1)));
    assert_eq!(draft.taxable_supply_date, Some(date(2026, 9, 30)));
    assert_eq!(draft.due_days, 60);
}

#[test]
fn only_the_gui_issues() {
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Mcp, &customer);
    for actor in [Actor::Mcp, Actor::Cli] {
        let err = service::issuing::issue_invoice(&mut db, actor, draft.id, today())
            .expect_err("refused");
        assert_eq!(err.code(), "gui_only");
    }
}

/// Issues a draft with these line prices, one piece each.
fn issue_prices(
    db: &mut Database,
    customer: &splatno_core::domain::contact::Contact,
    prices: &[&str],
) -> Result<splatno_core::domain::invoice::Invoice, Error> {
    let input = DraftInput {
        contact_id: Some(customer.id),
        lines: prices
            .iter()
            .map(|price| line("Vývoj", dec!(1), price))
            .collect(),
        ..DraftInput::default()
    };
    let draft = service::invoices::create_draft(db, Actor::Gui, input, today()).expect("draft");
    issue(db, draft.id)
}

#[test]
fn negative_total_is_refused_without_using_a_number() {
    let (mut db, customer) = ready_db();
    let err = issue_prices(&mut db, &customer, &["-500"]).expect_err("negative");
    assert_eq!(
        err.issues(),
        [Issue::new(IssueCode::NegativeTotal, "total")]
    );
    let next = issue_prices(&mut db, &customer, &["500"]).expect("positive");
    assert_eq!(next.number.as_deref(), Some("20260001"));
}

#[test]
fn discount_lines_and_a_zero_total_are_issued() {
    let (mut db, customer) = ready_db();
    let discounted = issue_prices(&mut db, &customer, &["1000", "-500"]).expect("discount");
    assert_eq!(discounted.totals.total, Amount::from_minor(50_000));
    let zero = issue_prices(&mut db, &customer, &["500", "-500"]).expect("zero");
    assert_eq!(zero.totals.total, Amount::ZERO);
}

// --- legal-fields table, one test per row -----------------------------------

#[test]
fn row_supplier_name_and_address() {
    let (mut db, customer) = ready_db();
    with_profile(&mut db, |p| {
        p.name = String::new();
        p.address.city = String::new();
    });
    let issues = issue_errors(&mut db, &customer);
    assert!(issues.contains(&Issue::new(IssueCode::Required, "supplier.name")));
    assert!(issues.contains(&Issue::new(IssueCode::Required, "supplier.address")));
}

#[test]
fn row_supplier_ico() {
    let (mut db, customer) = ready_db();
    with_profile(&mut db, |p| p.ico = None);
    assert_eq!(
        issue_errors(&mut db, &customer),
        [Issue::new(IssueCode::Required, "supplier.ico")]
    );
}

#[test]
fn row_registration_note() {
    let (mut db, customer) = ready_db();
    with_profile(&mut db, |p| p.registration_note = String::new());
    assert_eq!(
        issue_errors(&mut db, &customer),
        [Issue::new(
            IssueCode::Required,
            "supplier.registration_note"
        )]
    );
}

#[test]
fn row_supplier_dic_by_mode() {
    let (mut db, customer) = ready_db();
    with_profile(&mut db, |p| p.dic = None);
    // Non-payer: DIČ not needed.
    assert_eq!(issue_errors(&mut db, &customer), []);

    // Identified person, domestic customer: non-payer field set.
    set_mode(&mut db, VatMode::Identified);
    assert_eq!(issue_errors(&mut db, &customer), []);

    // Identified person, customer abroad: § 29 set, DIČ required.
    let foreign = service::contacts::create_contact(
        &mut db,
        Actor::Gui,
        ContactData {
            name: "Kunde GmbH".into(),
            dic: Some("DE123456789".into()),
            address: address("DE"),
            ..ContactData::default()
        },
    )
    .expect("foreign contact");
    assert_eq!(
        issue_errors(&mut db, &foreign),
        [Issue::new(IssueCode::Required, "supplier.dic")]
    );
}

#[test]
fn row_customer_name_and_address() {
    let (mut db, _) = ready_db();
    let no_contact = service::invoices::create_draft(
        &mut db,
        Actor::Gui,
        DraftInput {
            lines: vec![line("Práce", dec!(1), "100")],
            ..DraftInput::default()
        },
        today(),
    )
    .expect("draft");
    let err = issue(&mut db, no_contact.id).expect_err("no customer");
    assert_eq!(err.issues(), [Issue::new(IssueCode::Required, "customer")]);

    let incomplete = service::contacts::create_contact(
        &mut db,
        Actor::Gui,
        ContactData {
            name: "Bez adresy".into(),
            ..ContactData::default()
        },
    )
    .expect("contact");
    assert_eq!(
        issue_errors(&mut db, &incomplete),
        [Issue::new(IssueCode::Required, "customer.address")]
    );
}

#[test]
fn row_description_and_quantity() {
    let (mut db, customer) = ready_db();
    let draft = service::invoices::create_draft(
        &mut db,
        Actor::Gui,
        DraftInput {
            contact_id: Some(customer.id),
            lines: vec![line("", dec!(0), "100")],
            ..DraftInput::default()
        },
        today(),
    )
    .expect("draft");
    let err = issue(&mut db, draft.id).expect_err("refused");
    assert_eq!(
        err.issues(),
        [
            Issue::on_line(IssueCode::Required, "lines.description", 0),
            Issue::on_line(IssueCode::Required, "lines.quantity", 0),
        ]
    );
}

#[test]
fn row_vat_fields_impossible_for_non_payer() {
    let (mut db, customer) = ready_db();
    let mut with_vat = line("Práce", dec!(1), "100");
    with_vat.vat_rate = VatRate::new(dec!(21));
    let err = service::invoices::create_draft(
        &mut db,
        Actor::Mcp,
        DraftInput {
            contact_id: Some(customer.id),
            lines: vec![with_vat],
            ..DraftInput::default()
        },
        today(),
    )
    .expect_err("draft refused, not just the issue");
    assert_eq!(
        err.issues(),
        [Issue::on_line(
            IssueCode::NotAllowedForVatMode,
            "lines.vat_rate",
            0
        )]
    );
}

#[test]
fn row_vat_rate_required_for_payer() {
    let (mut db, customer) = ready_db();
    set_mode(&mut db, VatMode::Payer);
    let issues = issue_errors(&mut db, &customer);
    assert_eq!(
        issues,
        [
            Issue::on_line(IssueCode::Required, "lines.vat_rate", 0),
            Issue::on_line(IssueCode::Required, "lines.vat_rate", 1),
        ]
    );

    let mut taxed = line("Práce", dec!(1), "1000");
    taxed.vat_rate = VatRate::new(dec!(21));
    let draft = service::invoices::create_draft(
        &mut db,
        Actor::Gui,
        DraftInput {
            contact_id: Some(customer.id),
            lines: vec![taxed],
            ..DraftInput::default()
        },
        today(),
    )
    .expect("draft");
    let invoice = issue(&mut db, draft.id).expect("issue");
    assert_eq!(invoice.totals.vat, Amount::from_minor(21_000));
    assert_eq!(invoice.totals.total, Amount::from_minor(121_000));
    let supplier = invoice.supplier.expect("snapshot");
    assert_eq!(supplier.dic.as_deref(), Some("CZ12345679"));
}

#[test]
fn row_due_date_follows_contact_then_profile() {
    let (mut db, _) = ready_db();
    let customer = service::contacts::create_contact(
        &mut db,
        Actor::Gui,
        ContactData {
            default_due_days: Some(30),
            ..demo_customer()
        },
    )
    .expect("contact");
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    let invoice = issue(&mut db, draft.id).expect("issue");
    assert_eq!(invoice.due_date, Some(date(2026, 12, 2)));
}

#[test]
fn bank_account_is_required() {
    let mut db = Database::open_in_memory().expect("open");
    service::profile::save_profile(&mut db, Actor::Gui, demo_profile()).expect("profile");
    let customer =
        service::contacts::create_contact(&mut db, Actor::Gui, demo_customer()).expect("contact");
    assert_eq!(
        issue_errors(&mut db, &customer),
        [Issue::new(IssueCode::Required, "supplier.bank_account")]
    );
}

/// An account stored before the IBAN check was tightened may still carry
/// another country's IBAN; the QR code would then pay a different account
/// than the printed Czech number, so issuing refuses it.
#[test]
fn stored_iban_of_another_account_blocks_issuing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("splatno.db");
    let mut db = Database::open(&path).expect("open");
    service::profile::save_profile(&mut db, Actor::Gui, demo_profile()).expect("profile");
    service::profile::add_bank_account(&mut db, Actor::Gui, demo_account()).expect("account");
    let customer =
        service::contacts::create_contact(&mut db, Actor::Gui, demo_customer()).expect("contact");
    drop(db);
    let conn = rusqlite::Connection::open(&path).expect("raw");
    conn.execute(
        "UPDATE bank_accounts SET iban = 'GB82WEST12345698765432'",
        [],
    )
    .expect("old row");
    drop(conn);
    let mut db = Database::open(&path).expect("reopen");
    assert_eq!(
        issue_errors(&mut db, &customer),
        [Issue::new(
            IssueCode::InvalidFormat,
            "supplier.bank_account.iban"
        )]
    );
}

#[test]
fn mcp_may_not_change_settings() {
    let mut db = Database::open_in_memory().expect("open");
    let err = service::profile::save_profile(&mut db, Actor::Mcp, demo_profile()).expect_err("no");
    assert_eq!(err.code(), "gui_only");
}

#[test]
fn duplicate_creates_open_draft() {
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    let issued = issue(&mut db, draft.id).expect("issue");
    let copy = service::invoices::duplicate(&mut db, Actor::Gui, issued.id, today()).expect("dup");
    assert!(copy.is_draft());
    assert_eq!(copy.number, None);
    assert_eq!(copy.issue_date, None);
    assert_eq!(copy.lines, issued.lines);
    assert_eq!(copy.totals, issued.totals);
    let audit = db::audit::for_entity(db.conn(), "invoice", &copy.id.to_string()).expect("audit");
    let actions: Vec<_> = audit.iter().map(|e| e.action.as_str()).collect();
    assert_eq!(actions, ["duplicate"]);
}

#[test]
fn mark_paid_by_hand() {
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    let err = service::invoices::mark_paid(&mut db, Actor::Gui, draft.id, today(), today())
        .expect_err("draft cannot be paid");
    assert_eq!(err.code(), "invoice_not_payable");
    issue(&mut db, draft.id).expect("issue");
    let paid = service::invoices::mark_paid(
        &mut db,
        Actor::Gui,
        draft.id,
        date(2026, 11, 10),
        date(2026, 11, 10),
    )
    .expect("pay");
    assert_eq!(paid.status, InvoiceStatus::Paid);
    assert_eq!(paid.paid_at, Some(date(2026, 11, 10)));
}

#[test]
fn mark_paid_refuses_a_date_in_the_future() {
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    issue(&mut db, draft.id).expect("issue");
    let tomorrow = date(2026, 11, 3);
    let err = service::invoices::mark_paid(&mut db, Actor::Gui, draft.id, tomorrow, today())
        .expect_err("future");
    assert_eq!(err.issues(), [Issue::new(IssueCode::DateOrder, "paid_on")]);
    let stored = service::invoices::find(&db, &draft.id.to_string()).expect("find");
    assert_eq!(stored.status, InvoiceStatus::Issued);
    assert_eq!(stored.paid_at, None);
}

/// Advance payments are legal, so the day may precede the issue date.
#[test]
fn mark_paid_accepts_a_day_before_the_issue_date() {
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    issue(&mut db, draft.id).expect("issue");
    let advance = date(2026, 10, 20);
    let paid =
        service::invoices::mark_paid(&mut db, Actor::Gui, draft.id, advance, today()).expect("pay");
    assert_eq!(paid.paid_at, Some(advance));
}

#[test]
fn printed_text_rejects_bidi_overrides_and_controls() {
    let mut db = Database::open_in_memory().expect("open");
    let err = service::contacts::create_contact(
        &mut db,
        Actor::Mcp,
        ContactData {
            name: "Firma\u{202E}ab".into(),
            address: address("CZ"),
            ..ContactData::default()
        },
    )
    .expect_err("bidi override");
    assert_eq!(
        err.issues(),
        [Issue::new(IssueCode::InvalidFormat, "contact.name")]
    );

    let err = service::contacts::create_contact(
        &mut db,
        Actor::Mcp,
        ContactData {
            name: "x".repeat(201),
            ..ContactData::default()
        },
    )
    .expect_err("too long");
    assert_eq!(
        err.issues(),
        [Issue::new(IssueCode::OutOfRange, "contact.name")]
    );
}

#[test]
fn bank_account_checksums_are_enforced() {
    let mut db = Database::open_in_memory().expect("open");
    let mut account = demo_account();
    account.account_number = "1000000006".into();
    account.iban = Some("CZ6508000000192000145399".into());
    let err = service::profile::add_bank_account(&mut db, Actor::Gui, account).expect_err("bad");
    assert_eq!(
        err.issues(),
        [
            Issue::new(IssueCode::InvalidChecksum, "bank_account.account_number"),
            Issue::new(IssueCode::InvalidFormat, "bank_account.iban"),
        ]
    );
}
