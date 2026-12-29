//! End-to-end: `splatno mcp` driven over stdio like an AI client would.
//!
//! Each test writes a few JSON-RPC lines to the binary's stdin, closes it
//! and reads one reply line per request from stdout.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use chrono::{NaiveDate, TimeZone, Utc};
use serde_json::{Value, json};
use splatno_core::Database;
use splatno_core::bank::fio::FioRequest;
use splatno_core::bank::{MemorySecretStore, Reply, Transport, TransportFailure};
use splatno_core::domain::actor::Actor;
use splatno_core::domain::address::Address;
use splatno_core::domain::bank_movement::BankProvider;
use splatno_core::domain::contact::{Contact, ContactData};
use splatno_core::domain::invoice::{DraftInput, InvoiceStatus, LineInput};
use splatno_core::domain::pending::PendingState;
use splatno_core::domain::profile::{NewBankAccount, Profile};
use splatno_core::money::{Amount, Currency};
use splatno_core::service;
use splatno_core::service::bank::{self, PaymentSuggestion};

const TODAY: &str = "2026-11-28";

fn today() -> NaiveDate {
    TODAY.parse().expect("date")
}

fn address() -> Address {
    Address {
        street: "Demo 1".into(),
        city: "Praha".into(),
        postal_code: "110 00".into(),
        country: "CZ".into(),
    }
}

/// A database with the generated demo profile (made-up IČO and account
/// that pass their checksums) and one customer.
fn ready_db(path: &Path) -> (Database, Contact) {
    let mut db = Database::open(path).expect("open");
    let profile = Profile {
        name: "Jan Demo".into(),
        address: address(),
        ico: Some("12345679".into()),
        registration_note: "Fyzická osoba zapsaná v živnostenském rejstříku.".into(),
        ..Profile::default()
    };
    service::profile::save_profile(&mut db, Actor::Gui, profile).expect("profile");
    let account = NewBankAccount {
        label: "Main".into(),
        account_number: "1000000005".into(),
        bank_code: "2010".into(),
        iban: None,
        currency: Currency::Czk,
        is_default: true,
    };
    service::profile::add_bank_account(&mut db, Actor::Gui, account).expect("account");
    let customer = ContactData {
        name: "Odběratel s.r.o.".into(),
        ico: Some("00000078".into()),
        address: address(),
        email: Some("ucetni@example.com".into()),
        ..ContactData::default()
    };
    let customer =
        service::contacts::create_contact(&mut db, Actor::Gui, customer).expect("contact");
    (db, customer)
}

/// Sends `messages` (one per line) and returns every reply line, parsed.
fn session(db: &Path, messages: &[Value]) -> Vec<Value> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_splatno"))
        .env("SPLATNO_TEST_TODAY", TODAY)
        .arg("--db")
        .arg(db)
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start splatno mcp");
    {
        let mut stdin = child.stdin.take().expect("stdin");
        for message in messages {
            writeln!(stdin, "{message}").expect("write");
        }
    } // closing stdin ends the server
    let output = child.wait_with_output().expect("wait");
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout)
        .expect("utf-8")
        .lines()
        .map(|line| serde_json::from_str(line).expect("each stdout line is JSON"))
        .collect()
}

fn request(id: i64, method: &str, params: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })
}

fn call(id: i64, tool: &str, arguments: Value) -> Value {
    request(
        id,
        "tools/call",
        json!({ "name": tool, "arguments": arguments }),
    )
}

/// One tool call in a fresh session; returns (isError, structuredContent).
fn call_one(db: &Path, tool: &str, arguments: Value) -> (bool, Value) {
    let replies = session(db, &[call(1, tool, arguments)]);
    assert_eq!(replies.len(), 1, "{replies:?}");
    let result = &replies[0]["result"];
    let structured = result["structuredContent"].clone();
    // The text content carries the same JSON for clients without
    // structuredContent.
    let text: Value =
        serde_json::from_str(result["content"][0]["text"].as_str().expect("text")).expect("json");
    assert_eq!(text, structured);
    (result["isError"].as_bool().expect("isError"), structured)
}

#[test]
fn initialize_echoes_a_supported_version() {
    let dir = tempfile::tempdir().expect("temp dir");
    let db = dir.path().join("splatno.db");
    let replies = session(
        &db,
        &[
            request(
                1,
                "initialize",
                json!({ "protocolVersion": "2025-06-18",
                "capabilities": {}, "clientInfo": { "name": "test", "version": "1" } }),
            ),
            json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
            request(2, "ping", json!({})),
        ],
    );
    // The notification gets no reply.
    assert_eq!(replies.len(), 2, "{replies:?}");
    assert_eq!(replies[0]["id"], 1);
    assert_eq!(replies[0]["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(replies[0]["result"]["serverInfo"]["name"], "splatno");
    assert!(replies[0]["result"]["capabilities"]["tools"].is_object());
    assert_eq!(
        replies[1],
        json!({ "jsonrpc": "2.0", "id": 2, "result": {} })
    );
}

#[test]
fn initialize_offers_latest_version_for_unknown_one() {
    let dir = tempfile::tempdir().expect("temp dir");
    let db = dir.path().join("splatno.db");
    let replies = session(
        &db,
        &[request(
            1,
            "initialize",
            json!({ "protocolVersion": "1999-01-01" }),
        )],
    );
    assert_eq!(replies[0]["result"]["protocolVersion"], "2025-11-25");
}

#[test]
fn tools_list_has_no_gui_only_actions() {
    let dir = tempfile::tempdir().expect("temp dir");
    let db = dir.path().join("splatno.db");
    let replies = session(&db, &[request(1, "tools/list", json!({}))]);
    let tools = replies[0]["result"]["tools"].as_array().expect("tools");
    let names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
    for expected in [
        "splatno_guide",
        "get_overview",
        "list_invoices",
        "list_overdue_invoices",
        "get_reminder_text",
        "get_invoice",
        "create_draft",
        "update_draft",
        "request_issue",
    ] {
        assert!(
            names.contains(&expected),
            "{expected} missing from {names:?}"
        );
    }
    for forbidden in [
        "issue",
        "approve",
        "reject",
        "delete",
        "paid",
        "backup",
        "export",
        // The updater of the desktop app (ADR-0004).
        "install",
        "update_app",
        "update_check",
        "for_update",
    ] {
        assert!(
            !names
                .iter()
                .any(|name| name.contains(forbidden) && *name != "request_issue"),
            "{forbidden} must not be a tool: {names:?}"
        );
    }
    for tool in tools {
        assert_eq!(tool["inputSchema"]["type"], "object", "{tool}");
    }
}

#[test]
fn unknown_method_and_tool_are_protocol_errors() {
    let dir = tempfile::tempdir().expect("temp dir");
    let db = dir.path().join("splatno.db");
    let replies = session(
        &db,
        &[
            request(1, "resources/list", json!({})),
            call(2, "mark_paid", json!({ "invoice": "20260001" })),
        ],
    );
    assert_eq!(replies[0]["error"]["code"], -32601);
    assert_eq!(replies[1]["error"]["code"], -32602);
}

#[test]
fn malformed_line_gets_parse_error_and_server_continues() {
    let dir = tempfile::tempdir().expect("temp dir");
    let db = dir.path().join("splatno.db");
    let mut child = Command::new(env!("CARGO_BIN_EXE_splatno"))
        .arg("--db")
        .arg(&db)
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("start");
    {
        let mut stdin = child.stdin.take().expect("stdin");
        writeln!(stdin, "{{not json").expect("write");
        writeln!(stdin, "{}", request(7, "ping", json!({}))).expect("write");
    }
    let output = child.wait_with_output().expect("wait");
    let lines: Vec<Value> = String::from_utf8(output.stdout)
        .expect("utf-8")
        .lines()
        .map(|l| serde_json::from_str(l).expect("json"))
        .collect();
    assert_eq!(lines[0]["error"]["code"], -32700);
    assert_eq!(lines[1]["id"], 7);
}

#[test]
fn draft_created_over_mcp_waits_for_gui_approval() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("splatno.db");
    let (db, customer) = ready_db(&path);
    drop(db);

    let (failed, draft) = call_one(
        &path,
        "create_draft",
        json!({
            "contact_id": customer.id,
            "note": "Vývoj 11/2026",
            "lines": [{ "description": "Vývoj", "quantity": "160", "unit": "h",
                        "unit_price": 80000 }],
        }),
    );
    assert!(!failed, "{draft}");
    assert_eq!(draft["status"], "draft");
    assert_eq!(draft["created_by"], "mcp");
    assert_eq!(draft["totals"]["total"], 12_800_000);
    let id = draft["id"].as_str().expect("id").to_owned();

    let (failed, requested) = call_one(&path, "request_issue", json!({ "invoice": id }));
    assert!(!failed, "{requested}");
    assert_eq!(requested["request"]["state"], "pending");
    assert_eq!(requested["request"]["requested_by"], "mcp");

    // Still a draft until the desktop app approves.
    let (_, detail) = call_one(&path, "get_invoice", json!({ "invoice": id }));
    assert_eq!(detail["invoice"]["status"], "draft");
    assert_eq!(detail["requests"][0]["state"], "pending");

    let mut db = Database::open(&path).expect("open");
    let request_id = requested["request"]["id"]
        .as_str()
        .expect("request id")
        .parse()
        .expect("uuid");
    let approved =
        service::approvals::approve(&mut db, Actor::Gui, request_id, today()).expect("approve");
    assert_eq!(approved.state, PendingState::Approved);
    drop(db);

    let (_, detail) = call_one(&path, "get_invoice", json!({ "invoice": id }));
    assert_eq!(detail["invoice"]["status"], "issued");
    let number = detail["invoice"]["number"].as_str().expect("number");
    let (failed, email) = call_one(
        &path,
        "get_invoice_email_text",
        json!({ "invoice": number }),
    );
    assert!(!failed, "{email}");
    assert!(email["body"].as_str().expect("body").contains(number));
}

#[test]
fn issued_invoice_cannot_be_edited_over_mcp() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("splatno.db");
    let (mut db, customer) = ready_db(&path);
    let number = issue_demo_invoice(&mut db, &customer, "2026-11-01");
    drop(db);

    let (failed, error) = call_one(
        &path,
        "update_draft",
        json!({ "invoice": number, "note": "changed" }),
    );
    assert!(failed);
    assert_eq!(error["error"], "invoice_locked");
}

#[test]
fn unknown_argument_is_a_tool_error() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("splatno.db");
    let (db, customer) = ready_db(&path);
    drop(db);
    let (failed, error) = call_one(
        &path,
        "create_draft",
        json!({ "contact_id": customer.id, "due_day": 14,
                "lines": [{ "description": "x", "quantity": 1, "unit_price": 100 }] }),
    );
    assert!(failed);
    assert_eq!(error["error"], "invalid_arguments");
    assert!(
        error["message"]
            .as_str()
            .expect("message")
            .contains("due_day")
    );
}

#[test]
fn invalid_draft_reports_validation_issues() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("splatno.db");
    let (db, customer) = ready_db(&path);
    drop(db);
    let (failed, error) = call_one(
        &path,
        "create_draft",
        json!({ "contact_id": customer.id, "due_days": 100_000,
                "lines": [{ "description": "x", "quantity": 1, "unit_price": 100 }] }),
    );
    assert!(failed);
    assert_eq!(error["error"], "validation_failed");
    assert_eq!(error["issues"][0]["field"], "due_days");
}

#[test]
fn overdue_invoices_report_days_overdue() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("splatno.db");
    let (mut db, customer) = ready_db(&path);
    // Issued 2026-10-01 with 14 due days: due 2026-10-15, 44 days before TODAY.
    let number = issue_demo_invoice(&mut db, &customer, "2026-10-01");
    drop(db);

    let (failed, overdue) = call_one(&path, "list_overdue_invoices", json!({}));
    assert!(!failed, "{overdue}");
    assert_eq!(overdue["overdue"][0]["number"], number.as_str());
    assert_eq!(overdue["overdue"][0]["days_overdue"], 44);

    let (failed, reminder) = call_one(&path, "get_reminder_text", json!({ "invoice": number }));
    assert!(!failed, "{reminder}");
    assert!(reminder["body"].as_str().expect("body").contains(&number));

    let (_, listed) = call_one(&path, "list_invoices", json!({ "status": "issued" }));
    assert_eq!(listed["invoices"][0]["overdue"], true);
}

#[test]
fn update_contact_keeps_fields_not_given() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("splatno.db");
    let (db, customer) = ready_db(&path);
    drop(db);
    let (failed, updated) = call_one(
        &path,
        "update_contact",
        json!({ "id": customer.id, "address": { "street": "Nová 2" } }),
    );
    assert!(!failed, "{updated}");
    assert_eq!(updated["address"]["street"], "Nová 2");
    assert_eq!(updated["address"]["city"], "Praha");
    assert_eq!(updated["ico"], "00000078");
    assert_eq!(updated["email"], "ucetni@example.com");
}

/// Issues a one-line draft dated `issue_date` with 14 due days from the
/// desktop app; returns its number.
fn issue_demo_invoice(db: &mut Database, customer: &Contact, issue_date: &str) -> String {
    let input = DraftInput {
        contact_id: Some(customer.id),
        issue_date: Some(issue_date.parse().expect("date")),
        due_days: Some(14),
        lines: vec![LineInput {
            description: "Vývoj".into(),
            quantity: 1.into(),
            unit: "ks".into(),
            unit_price: Amount::from_minor(100_000),
            vat_rate: None,
        }],
        ..DraftInput::default()
    };
    let draft = service::invoices::create_draft(db, Actor::Gui, input, today()).expect("draft");
    let issued = service::issuing::issue_invoice(db, Actor::Gui, draft.id, today()).expect("issue");
    assert_eq!(issued.status, InvoiceStatus::Issued);
    issued.number.expect("number")
}

/// A bank with one prepared answer.
struct FakeBank(String);

impl Transport for FakeBank {
    fn get(&self, _request: &FioRequest) -> Result<Reply, TransportFailure> {
        Ok(Reply {
            status: 200,
            body: self.0.clone().into_bytes(),
        })
    }
}

/// Name of the made-up payer; it must never reach an AI client.
const PAYER: &str = "Utajený Plátce";

/// Downloads movements (id, booking day, crowns, variable symbol). The order
/// is the amount, so opposite amounts are a payment and its reversal.
fn download(db: &mut Database, hour: u32, movements: &[(u32, &str, i64, &str)]) {
    let rows: Vec<Value> = movements
        .iter()
        .map(|(id, day, amount, symbol)| {
            json!({
                "column22": { "value": id },
                "column0": { "value": format!("{day}+0100") },
                "column1": { "value": amount },
                "column14": { "value": "CZK" },
                "column5": { "value": symbol },
                "column10": { "value": PAYER },
                "column17": { "value": amount.abs() },
            })
        })
        .collect();
    let answer = json!({ "accountStatement": {
        "info": { "accountId": "1000000005", "bankId": "2010", "currency": "CZK",
                  "iban": "CZ8920100000001000000005" },
        "transactionList": { "transaction": rows },
    } });
    let account = service::queries::settings(db)
        .expect("settings")
        .bank_accounts[0]
        .id;
    let secrets = MemorySecretStore::new();
    let token = "FakeToken".repeat(8)[..64].to_owned();
    bank::set_provider(db, Actor::Gui, account, BankProvider::Fio, &secrets).expect("Fio");
    bank::save_token(db, Actor::Gui, account, &token, &secrets).expect("token");
    let now = Utc
        .with_ymd_and_hms(2026, 11, 28, hour, 0, 0)
        .single()
        .expect("time");
    bank::sync(
        db,
        Actor::Gui,
        account,
        &secrets,
        &FakeBank(answer.to_string()),
        &|| now,
    )
    .expect("sync");
}

/// Confirms the only candidate of a suggestion, as the desktop app does.
fn confirm(db: &mut Database, suggestion: &PaymentSuggestion) {
    let [candidate] = suggestion.candidates.as_slice() else {
        panic!("one candidate expected: {suggestion:?}");
    };
    bank::confirm_payment(
        db,
        Actor::Gui,
        suggestion.movement.id,
        candidate.invoice_id,
        &candidate.into(),
        today(),
    )
    .expect("confirm");
}

/// AI clients see what is still owed, the same everywhere, and nothing else
/// from the bank.
#[test]
fn outstanding_amounts_are_shown_without_bank_detail() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("splatno.db");
    let (mut db, customer) = ready_db(&path);
    let part_paid = issue_demo_invoice(&mut db, &customer, "2026-10-01");
    let reversed = issue_demo_invoice(&mut db, &customer, "2026-10-01");
    let payments = [
        (1, "2026-11-10", 400, part_paid.as_str()),
        (2, "2026-11-11", 1000, reversed.as_str()),
    ];
    download(&mut db, 9, &payments);
    let suggestions = bank::overview(&mut db, Actor::Gui)
        .expect("overview")
        .suggestions;
    assert_eq!(suggestions.len(), 2);
    for suggestion in &suggestions {
        confirm(&mut db, suggestion);
    }
    let [first, second] = payments;
    download(
        &mut db,
        10,
        &[first, second, (3, "2026-11-20", -1000, reversed.as_str())],
    );
    drop(db);

    let (_, listed) = call_one(&path, "list_invoices", json!({}));
    let (_, overview) = call_one(&path, "get_overview", json!({}));
    let (_, alerts) = call_one(&path, "list_overdue_invoices", json!({}));
    let mut answers = vec![listed.clone(), overview.clone(), alerts.clone()];
    for (number, status, owed) in [
        (&part_paid, "partially_paid", 60_000),
        (&reversed, "paid", 100_000),
    ] {
        let row = listed["invoices"]
            .as_array()
            .expect("list")
            .iter()
            .find(|row| row["number"] == number.as_str())
            .expect("listed");
        let (_, detail) = call_one(&path, "get_invoice", json!({ "invoice": number }));
        assert_eq!(row["status"], status);
        assert_eq!(detail["invoice"]["status"], status);
        for invoice in [row, &detail] {
            assert_eq!(invoice["outstanding"], owed, "{invoice}");
        }
        answers.push(detail);
    }
    // Overdue goes by the status, so the reversed one is not there.
    for overdue in [&overview["overdue"], &alerts["overdue"]] {
        assert_eq!(overdue.as_array().map(Vec::len), Some(1), "{overdue}");
        assert_eq!(overdue[0]["number"], part_paid.as_str());
        assert_eq!(overdue[0]["outstanding"], 60_000, "{overdue}");
    }
    assert_eq!(overview["outstanding"]["unpaid"], 160_000);
    let (_, reminder) = call_one(&path, "get_reminder_text", json!({ "invoice": part_paid }));
    let body = reminder["body"].as_str().expect("body");
    assert!(body.contains("600,00 Kč"), "{body}");
    answers.push(reminder);

    for answer in answers {
        let text = answer.to_string();
        for hidden in ["payment_reversed", "\"received\"", PAYER, "2026-11-20"] {
            assert!(!text.contains(hidden), "{hidden}: {text}");
        }
    }
}

/// Writes raw bytes to the server and returns the parsed reply lines.
fn raw_session(db: &Path, input: &[u8]) -> Vec<Value> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_splatno"))
        .env("SPLATNO_TEST_TODAY", TODAY)
        .arg("--db")
        .arg(db)
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("start");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(input)
        .expect("write");
    let output = child.wait_with_output().expect("wait");
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout)
        .expect("utf-8")
        .lines()
        .map(|l| serde_json::from_str(l).expect("json"))
        .collect()
}

#[test]
fn notifications_and_responses_get_no_reply() {
    let dir = tempfile::tempdir().expect("temp dir");
    let db = dir.path().join("splatno.db");
    let replies = session(
        &db,
        &[
            json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
            json!({ "jsonrpc": "2.0", "id": 5, "result": {} }),
            json!({ "jsonrpc": "2.0", "id": 6, "error": { "code": 1, "message": "x" } }),
        ],
    );
    assert!(replies.is_empty(), "{replies:?}");
}

#[test]
fn crlf_lines_and_string_ids_work() {
    let dir = tempfile::tempdir().expect("temp dir");
    let db = dir.path().join("splatno.db");
    let input = format!(
        "{}\r\n{}\r\n",
        json!({ "jsonrpc": "2.0", "id": "a-1", "method": "ping" }),
        json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
    );
    let replies = raw_session(&db, input.as_bytes());
    assert_eq!(
        replies[0],
        json!({ "jsonrpc": "2.0", "id": "a-1", "result": {} })
    );
    assert!(replies[1]["result"]["tools"].is_array());
}

#[test]
fn invalid_utf8_gets_parse_error_and_server_continues() {
    let dir = tempfile::tempdir().expect("temp dir");
    let db = dir.path().join("splatno.db");
    let mut input = b"\xff\xfe\n".to_vec();
    input.extend_from_slice(format!("{}\n", request(3, "ping", json!({}))).as_bytes());
    let replies = raw_session(&db, &input);
    assert_eq!(replies[0]["error"]["code"], -32700);
    assert_eq!(replies[1]["id"], 3);
}

#[test]
fn overlong_line_is_refused_and_server_continues() {
    let dir = tempfile::tempdir().expect("temp dir");
    let db = dir.path().join("splatno.db");
    let mut input = vec![b' '; 1024 * 1024 + 10];
    input.push(b'\n');
    input.extend_from_slice(format!("{}\n", request(4, "ping", json!({}))).as_bytes());
    let replies = raw_session(&db, &input);
    assert_eq!(replies[0]["error"]["code"], -32600);
    assert_eq!(replies[1]["id"], 4);
}

#[test]
fn non_object_arguments_are_a_tool_error() {
    let dir = tempfile::tempdir().expect("temp dir");
    let db = dir.path().join("splatno.db");
    let (failed, error) = call_one(&db, "get_invoice", json!(["20260001"]));
    assert!(failed);
    assert_eq!(error["error"], "invalid_arguments");
}

#[test]
fn unknown_nested_field_is_a_tool_error() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("splatno.db");
    let (db, customer) = ready_db(&path);
    drop(db);
    let (failed, error) = call_one(
        &path,
        "create_draft",
        json!({ "contact_id": customer.id,
                "lines": [{ "description": "x", "quantity": 1, "unit_price": 100,
                            "unti": "h" }] }),
    );
    assert!(failed);
    assert!(
        error["message"]
            .as_str()
            .expect("message")
            .contains("lines[0].unti"),
        "{error}"
    );

    let (failed, error) = call_one(
        &path,
        "update_contact",
        json!({ "id": customer.id, "address": { "steet": "x" } }),
    );
    assert!(failed);
    assert!(
        error["message"]
            .as_str()
            .expect("message")
            .contains("address.steet")
    );
}

#[test]
fn null_means_not_given() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("splatno.db");
    let (db, customer) = ready_db(&path);
    drop(db);
    let (failed, draft) = call_one(
        &path,
        "create_draft",
        json!({ "contact_id": customer.id, "note": null, "issue_date": null,
                "lines": [{ "description": "x", "quantity": 1, "unit_price": 100 }] }),
    );
    assert!(!failed, "{draft}");
    let (failed, updated) = call_one(
        &path,
        "update_contact",
        json!({ "id": customer.id, "email": null }),
    );
    assert!(!failed, "{updated}");
    assert_eq!(updated["email"], "ucetni@example.com");
}

#[test]
fn update_draft_changes_given_fields_and_stales_the_request() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("splatno.db");
    let (db, customer) = ready_db(&path);
    drop(db);
    let (_, draft) = call_one(
        &path,
        "create_draft",
        json!({ "contact_id": customer.id, "note": "Říjen",
                "lines": [{ "description": "Vývoj", "quantity": 10, "unit_price": 80000 }] }),
    );
    let id = draft["id"].as_str().expect("id").to_owned();
    let (_, requested) = call_one(&path, "request_issue", json!({ "invoice": id }));

    let (failed, updated) = call_one(
        &path,
        "update_draft",
        json!({ "invoice": id, "lines": [{ "description": "Vývoj", "quantity": "12.5",
                                           "unit_price": 80000 }] }),
    );
    assert!(!failed, "{updated}");
    assert_eq!(updated["note"], "Říjen");
    assert_eq!(updated["totals"]["total"], 1_000_000);

    // The request pinned the old draft, so the desktop app refuses it.
    let mut db = Database::open(&path).expect("open");
    let request_id = requested["request"]["id"]
        .as_str()
        .expect("request id")
        .parse()
        .expect("uuid");
    let err = service::approvals::approve(&mut db, Actor::Gui, request_id, today())
        .expect_err("stale request");
    assert_eq!(err.code(), "draft_changed_since_request");
}

/// AC-21: the bank sync adds no tool and no bank data to what an AI client
/// sees.
#[test]
fn bank_data_is_not_offered_over_mcp() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("splatno.db");
    let (mut db, customer) = ready_db(&path);
    let number = issue_demo_invoice(&mut db, &customer, "2026-11-28");
    drop(db);
    let replies = session(&path, &[request(1, "tools/list", json!({}))]);
    let tools = replies[0]["result"]["tools"].as_array().expect("tools");
    let names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
    assert_eq!(
        names,
        [
            "splatno_guide",
            "get_overview",
            "list_invoices",
            "list_overdue_invoices",
            "get_invoice",
            "get_invoice_email_text",
            "get_reminder_text",
            "search_contacts",
            "get_contact",
            "lookup_company_in_ares",
            "create_contact",
            "update_contact",
            "create_draft",
            "update_draft",
            "duplicate_invoice",
            "request_issue",
        ]
    );
    let (is_error, invoice) = call_one(&path, "get_invoice", json!({ "invoice": number }));
    assert!(!is_error, "{invoice}");
    let text = invoice.to_string();
    for key in ["movement", "suggestions", "linked", "counter_name", "token"] {
        assert!(!text.contains(key), "{key} in {text}");
    }
}

/// A draft nobody could approve is refused while the AI can still fix it.
#[test]
fn a_draft_without_lines_cannot_be_requested() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("splatno.db");
    let (mut db, customer) = ready_db(&path);
    let input = splatno_core::domain::invoice::DraftInput {
        contact_id: Some(customer.id),
        ..Default::default()
    };
    let draft =
        service::invoices::create_draft(&mut db, Actor::Gui, input, today()).expect("draft");
    drop(db);
    let (failed, error) = call_one(
        &path,
        "request_issue",
        json!({ "invoice": draft.id.to_string() }),
    );
    assert!(failed, "{error}");
    assert_eq!(error["issues"][0]["field"], "lines", "{error}");
}

#[test]
fn an_empty_string_clears_an_optional_text() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("splatno.db");
    let (db, customer) = ready_db(&path);
    drop(db);
    let (failed, updated) = call_one(
        &path,
        "update_contact",
        json!({ "id": customer.id, "email": "" }),
    );
    assert!(!failed, "{updated}");
    assert!(updated["email"].is_null(), "{updated}");
}
