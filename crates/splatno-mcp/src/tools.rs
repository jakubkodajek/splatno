//! The tools an AI client sees. Each one parses its arguments, calls one
//! `splatno_core::service` function (or the ARES lookup) with
//! [`Actor::Mcp`] and returns JSON.
//!
//! What is deliberately missing: issue, approve, reject, delete a draft,
//! mark paid, settings, backups and writing files. The core refuses those
//! for `Actor::Mcp` anyway (`service::require_gui`, `require_not_mcp`); not
//! listing them keeps the model from trying.
//!
//! To add a tool: write a `fn(&mut Context, Value) -> Outcome`, add a
//! [`Tool`] entry to [`TOOLS`] with its JSON Schema, and add a test in
//! `tests/mcp.rs`.

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use splatno_core::ares::{self, AresError};
use splatno_core::db::invoices::InvoiceFilter;
use splatno_core::domain::actor::Actor;
use splatno_core::domain::contact::{ContactData, ContactPatch};
use splatno_core::domain::invoice::{DraftInput, DraftPatch, InvoiceStatus};
use splatno_core::service;

use super::Context;

/// Every change made through the MCP server is recorded with this actor.
const ACTOR: Actor = Actor::Mcp;

/// Default and largest page for list tools (the core caps lists at 100).
const DEFAULT_LIMIT: u32 = 50;
const MAX_LIMIT: u32 = 100;

type Outcome = Result<Value, ToolError>;

/// One tool: what `tools/list` shows and the function `tools/call` runs.
struct Tool {
    name: &'static str,
    title: &'static str,
    description: &'static str,
    /// JSON Schema of the arguments object.
    schema: fn() -> Value,
    /// Only reads data (MCP `readOnlyHint`).
    read_only: bool,
    /// Talks to the outside world (MCP `openWorldHint`); only the ARES
    /// lookup does.
    open_world: bool,
    run: fn(&mut Context, Value) -> Outcome,
}

/// What the AI should know before it starts: conventions, the safety
/// model and typical requests (`splatno_guide`).
pub const GUIDE: &str = include_str!("guide.md");

const TOOLS: &[Tool] = &[
    Tool {
        name: "splatno_guide",
        title: "Guide",
        description: "How Splatno works: what you may do and what only the user does, \
            amounts in haléře, dates, and the steps for typical requests (this month's \
            invoice, a new client, reminders). Read it before your first other call.",
        schema: no_arguments,
        read_only: true,
        open_world: false,
        run: splatno_guide,
    },
    Tool {
        name: "get_overview",
        title: "Overview",
        description: "Dashboard figures for today: invoiced and paid this month and year, \
            unpaid and overdue totals, the most overdue invoices, income per client, the VAT \
            registration and flat-tax trackers, and how many drafts and approval requests \
            are open.",
        schema: no_arguments,
        read_only: true,
        open_world: false,
        run: get_overview,
    },
    Tool {
        name: "list_invoices",
        title: "List invoices",
        description: "Invoices newest first, one page. Each row has id, number (none for \
            drafts), status, overdue, customer_name, issue_date, due_date, paid_at, total, \
            received, outstanding (minor units) and currency. Unpaid issued invoices have \
            status 'issued', partly paid ones 'partially_paid'; `outstanding` is what is \
            still owed.",
        schema: list_invoices_schema,
        read_only: true,
        open_world: false,
        run: list_invoices,
    },
    Tool {
        name: "list_overdue_invoices",
        title: "List overdue invoices",
        description: "Issued, unpaid invoices whose due date has passed (`overdue`, oldest \
            due date first, with days_overdue) and those due today or tomorrow \
            (`due_soon`). Use it to decide whom to remind; get_reminder_text drafts the \
            e-mail.",
        schema: no_arguments,
        read_only: true,
        open_world: false,
        run: list_overdue_invoices,
    },
    Tool {
        name: "get_invoice",
        title: "Get invoice",
        description: "One invoice with its lines and totals, the current customer contact, \
            whether it is overdue, and its approval requests (state pending, approved or \
            rejected, with the user's reason).",
        schema: invoice_ref_schema,
        read_only: true,
        open_world: false,
        run: get_invoice,
    },
    Tool {
        name: "get_invoice_email_text",
        title: "Invoice e-mail text",
        description: "Ready-to-send e-mail subject and body for an issued invoice, in the \
            invoice's language. Splatno does not send e-mail; give the text to the user.",
        schema: invoice_ref_schema,
        read_only: true,
        open_world: false,
        run: get_invoice_email_text,
    },
    Tool {
        name: "get_reminder_text",
        title: "Payment reminder text",
        description: "Polite payment reminder (upomínka) e-mail subject and body for an \
            overdue invoice, in the invoice's language. Refused with invoice_not_overdue \
            otherwise. Splatno does not send e-mail; give the text to the user.",
        schema: invoice_ref_schema,
        read_only: true,
        open_world: false,
        run: get_reminder_text,
    },
    Tool {
        name: "search_contacts",
        title: "Search contacts",
        description: "Contacts (customers) whose name contains the query or whose IČO \
            starts with it. An empty query lists all contacts.",
        schema: search_contacts_schema,
        read_only: true,
        open_world: false,
        run: search_contacts,
    },
    Tool {
        name: "get_contact",
        title: "Get contact",
        description: "One contact by id.",
        schema: contact_id_schema,
        read_only: true,
        open_world: false,
        run: get_contact,
    },
    Tool {
        name: "lookup_company_in_ares",
        title: "Look up a company in ARES",
        description: "Looks up a Czech company or sole trader by IČO in ARES, the public \
            business register, and returns name, DIČ and address. Nothing is saved; pass \
            the result to create_contact.",
        schema: ares_schema,
        read_only: true,
        open_world: true,
        run: lookup_company_in_ares,
    },
    Tool {
        name: "create_contact",
        title: "Create contact",
        description: "Creates a customer contact. Only name is required; the address must \
            be complete before an invoice to this contact can be issued.",
        schema: create_contact_schema,
        read_only: false,
        open_world: false,
        run: create_contact,
    },
    Tool {
        name: "update_contact",
        title: "Update contact",
        description: "Changes the given fields of a contact; fields left out (or null) \
            stay as they are, and an empty string clears an optional text (IČO, DIČ, \
            e-mail). Changing name, IČO, DIČ or \
            address drops the stored ARES record. Issued invoices keep the customer data they were issued with. An open \
            issue request for a draft to this contact can no longer be approved after \
            the change; request issuing again.",
        schema: update_contact_schema,
        read_only: false,
        open_world: false,
        run: update_contact,
    },
    Tool {
        name: "create_draft",
        title: "Create draft invoice",
        description: "Creates a draft invoice. Due days and language default to the \
            contact's, then the profile's. Leave issue_date out to issue it with the day \
            the user approves it. Returns the draft with its id and computed totals; check \
            the total with the user.",
        schema: create_draft_schema,
        read_only: false,
        open_world: false,
        run: create_draft,
    },
    Tool {
        name: "update_draft",
        title: "Update draft invoice",
        description: "Changes the given fields of a draft; fields left out stay as they \
            are, lines, when given, replace all lines, and an empty note clears the note. \
            Changing the customer without due_days takes over the new customer's due days, \
            if it has any. Refused once the invoice is issued (error invoice_locked).",
        schema: update_draft_schema,
        read_only: false,
        open_world: false,
        run: update_draft,
    },
    Tool {
        name: "duplicate_invoice",
        title: "Duplicate invoice",
        description: "Copies any invoice (draft or issued) into a new draft with the same \
            customer, lines, due days, language and note, and open dates. The usual way to \
            prepare next month's invoice for a regular client.",
        schema: invoice_ref_schema,
        read_only: false,
        open_world: false,
        run: duplicate_invoice,
    },
    Tool {
        name: "request_issue",
        title: "Request issuing a draft",
        description: "Asks the user to issue a draft. It does not issue: the request \
            appears in the desktop app under 'Ke schválení' (approvals), where the user \
            approves or rejects it. The request pins the draft as it is now; any later \
            change to the draft or its customer makes it unapprovable, so call this last. \
            Check the outcome later with get_invoice.",
        schema: invoice_ref_schema,
        read_only: false,
        open_world: false,
        run: request_issue,
    },
];

/// The `tools` array for `tools/list`, in a fixed order.
pub fn definitions() -> Vec<Value> {
    TOOLS
        .iter()
        .map(|tool| {
            json!({
                "name": tool.name,
                "title": tool.title,
                "description": tool.description,
                "inputSchema": (tool.schema)(),
                "annotations": {
                    "title": tool.title,
                    "readOnlyHint": tool.read_only,
                    // No tool deletes or overwrites anything that is not a
                    // draft or a contact the AI may edit anyway.
                    "destructiveHint": false,
                    "openWorldHint": tool.open_world,
                },
            })
        })
        .collect()
}

/// Runs a tool. `None` if no tool has this name.
pub fn call(ctx: &mut Context, name: &str, mut arguments: Value) -> Option<Outcome> {
    let tool = TOOLS.iter().find(|tool| tool.name == name)?;
    // `null` means "not given", the same as leaving the field out. An empty
    // string is a value: it clears an optional text.
    drop_nulls(&mut arguments);
    if let Err(err) = check_arguments(&(tool.schema)(), &mut arguments, "") {
        return Some(Err(err));
    }
    Some((tool.run)(ctx, arguments))
}

fn drop_nulls(value: &mut Value) {
    match value {
        Value::Object(map) => {
            map.retain(|_, v| !v.is_null());
            map.values_mut().for_each(drop_nulls);
        }
        Value::Array(items) => items.iter_mut().for_each(drop_nulls),
        _ => {}
    }
}

/// Checks `value` against `schema`, so a tool accepts what its schema says
/// and nothing else, and every refusal names the field. Covers the keywords
/// the schemas below use: `type`, `enum`, `minimum`, `maximum`, `format`,
/// `minItems`, `items`, `properties` and `required`; a field outside
/// `properties` is refused, because a misspelt one (`due_day`, `unti`) would
/// otherwise be silently ignored. The rules for the values themselves (a
/// valid IČO, text lengths) are core's.
///
/// `800.0` is an integer in JSON Schema (validation, section 6.1.1) but not
/// for serde, so it is rewritten as `800`.
fn check_arguments(schema: &Value, value: &mut Value, path: &str) -> Result<(), ToolError> {
    let what = if path.is_empty() {
        "arguments".to_owned()
    } else {
        format!("`{path}`")
    };
    let refuse = |rule: String| Err(ToolError::Arguments(format!("{what} {rule}")));

    let types: Vec<&str> = match &schema["type"] {
        Value::Array(types) => types.iter().filter_map(Value::as_str).collect(),
        other => other.as_str().into_iter().collect(),
    };
    if types.contains(&"integer")
        && let Some(whole) = value.as_f64().filter(|n| n.fract() == 0.0)
        && value.is_f64()
        // Every whole number up to here is exact in a double.
        && whole.abs() <= 9_007_199_254_740_992.0
    {
        *value = json!(whole as i64);
    }
    if !types.is_empty() && !types.iter().any(|name| has_type(value, name)) {
        return refuse(format!("must be of type {}", types.join(" or ")));
    }
    if let Some(allowed) = schema["enum"].as_array()
        && !allowed.contains(value)
    {
        let allowed: Vec<&str> = allowed.iter().filter_map(Value::as_str).collect();
        return refuse(format!("must be one of: {}", allowed.join(", ")));
    }
    if let Some(number) = value.as_i64() {
        if let Some(min) = schema["minimum"].as_i64().filter(|min| number < *min) {
            return refuse(format!("must be at least {min}"));
        }
        if let Some(max) = schema["maximum"].as_i64().filter(|max| number > *max) {
            return refuse(format!("must be at most {max}"));
        }
    }
    if let Some(text) = value.as_str() {
        match schema["format"].as_str() {
            Some("date") if text.parse::<chrono::NaiveDate>().is_err() => {
                return refuse("must be an existing date written as YYYY-MM-DD".to_owned());
            }
            Some("decimal") if !is_decimal(text) => {
                return refuse("must be a decimal number such as 12.5".to_owned());
            }
            _ => {}
        }
    }
    if let Some(items) = value.as_array_mut() {
        if let Some(min) = schema["minItems"].as_u64()
            && (items.len() as u64) < min
        {
            return refuse(format!("must have at least {min} item(s)"));
        }
        for (index, item) in items.iter_mut().enumerate() {
            check_arguments(&schema["items"], item, &format!("{path}[{index}]"))?;
        }
    }
    if let Some(given) = value.as_object_mut() {
        let field = |key: &str| {
            if path.is_empty() {
                key.to_owned()
            } else {
                format!("{path}.{key}")
            }
        };
        for (key, item) in given.iter_mut() {
            let field = field(key);
            let Some(schema) = schema["properties"].get(key) else {
                return Err(ToolError::Arguments(format!("unknown field `{field}`")));
            };
            check_arguments(schema, item, &field)?;
        }
        let required = schema["required"].as_array().into_iter().flatten();
        if let Some(missing) = required
            .filter_map(Value::as_str)
            .find(|key| !given.contains_key(*key))
        {
            return Err(ToolError::Arguments(format!(
                "missing field `{}`",
                field(missing)
            )));
        }
    }
    Ok(())
}

/// Whether `value` has the JSON Schema type `name`.
fn has_type(value: &Value, name: &str) -> bool {
    match name {
        "object" => value.is_object(),
        "array" => value.is_array(),
        "string" => value.is_string(),
        "number" => value.is_number(),
        "integer" => value.is_i64(),
        _ => false,
    }
}

/// Digits with an optional sign and one decimal point.
fn is_decimal(text: &str) -> bool {
    let digits = text.strip_prefix('-').unwrap_or(text);
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, "0"));
    [whole, fraction]
        .iter()
        .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

// --- errors -----------------------------------------------------------------

/// Why a tool call failed, as the model reads it: a stable code first.
#[derive(Debug)]
pub enum ToolError {
    /// The arguments do not match the schema.
    Arguments(String),
    Core(splatno_core::Error),
    Ares(AresError),
    Other(anyhow::Error),
}

impl ToolError {
    pub fn to_json(&self) -> Value {
        match self {
            ToolError::Arguments(message) => {
                json!({ "error": "invalid_arguments", "message": message })
            }
            ToolError::Core(err) => {
                // I/O and SQLite errors can carry local paths or SQL; the
                // model gets the code, stderr (the client's log) the detail.
                let message = match err {
                    splatno_core::Error::Io(_)
                    | splatno_core::Error::Database(_)
                    | splatno_core::Error::Json(_) => {
                        crate::log(format_args!("{err}"));
                        "internal error; details are in the server log".to_owned()
                    }
                    _ => err.to_string(),
                };
                json!({ "error": err.code(), "issues": err.issues(), "message": message })
            }
            ToolError::Ares(err) => {
                let issues = match err {
                    AresError::InvalidIco(issue) => vec![issue.clone()],
                    _ => Vec::new(),
                };
                json!({ "error": err.code(), "issues": issues, "message": err.to_string() })
            }
            ToolError::Other(err) => {
                crate::log(format_args!("{err:#}"));
                json!({ "error": "internal",
                        "message": "internal error; details are in the server log" })
            }
        }
    }
}

impl From<splatno_core::Error> for ToolError {
    fn from(err: splatno_core::Error) -> Self {
        ToolError::Core(err)
    }
}

impl From<AresError> for ToolError {
    fn from(err: AresError) -> Self {
        ToolError::Ares(err)
    }
}

impl From<serde_json::Error> for ToolError {
    fn from(err: serde_json::Error) -> Self {
        ToolError::Other(err.into())
    }
}

fn args<T: DeserializeOwned>(arguments: Value) -> Result<T, ToolError> {
    serde_json::from_value(arguments).map_err(|err| ToolError::Arguments(err.to_string()))
}

fn today(ctx: &Context) -> Result<chrono::NaiveDate, ToolError> {
    (ctx.today)().map_err(ToolError::Other)
}

fn to_json(value: &impl serde::Serialize) -> Outcome {
    Ok(serde_json::to_value(value)?)
}

// --- tools ------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct NoArgs {}

fn splatno_guide(_ctx: &mut Context, arguments: Value) -> Outcome {
    args::<NoArgs>(arguments)?;
    Ok(json!({ "guide": GUIDE }))
}

fn get_overview(ctx: &mut Context, arguments: Value) -> Outcome {
    args::<NoArgs>(arguments)?;
    let today = today(ctx)?;
    let mut overview = to_json(&service::overview::dashboard(&mut ctx.db, today)?)?;
    hide_outstanding(&mut overview["overdue"]);
    Ok(overview)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ListInvoicesArgs {
    status: Option<InvoiceStatus>,
    contact_id: Option<i64>,
    issued_from: Option<chrono::NaiveDate>,
    issued_to: Option<chrono::NaiveDate>,
    limit: Option<u32>,
    #[serde(default)]
    offset: u32,
}

fn list_invoices(ctx: &mut Context, arguments: Value) -> Outcome {
    let a: ListInvoicesArgs = args(arguments)?;
    let filter = InvoiceFilter {
        status: a.status,
        contact_id: a.contact_id,
        issued_from: a.issued_from,
        issued_to: a.issued_to,
        // The MCP tools offer no tag filter yet (a follow-up of PR #13).
        tag_id: None,
        limit: page_size(a.limit),
        offset: a.offset,
    };
    let today = today(ctx)?;
    let invoices = service::queries::invoice_summaries(&mut ctx.db, &filter, today)?;
    let mut invoices = to_json(&invoices)?;
    for row in rows(&mut invoices) {
        hide_reversal(row);
    }
    Ok(json!({ "today": today, "invoices": invoices }))
}

fn list_overdue_invoices(ctx: &mut Context, arguments: Value) -> Outcome {
    args::<NoArgs>(arguments)?;
    let today = today(ctx)?;
    let alerts = service::overview::payment_alerts(&mut ctx.db, today)?;
    let overdue: Vec<Value> = alerts
        .overdue
        .iter()
        .map(|invoice| {
            let mut row = serde_json::to_value(invoice)?;
            row["days_overdue"] = json!((today - invoice.due_date).num_days());
            Ok(row)
        })
        .collect::<Result<_, serde_json::Error>>()?;
    let mut overdue = Value::Array(overdue);
    let mut due_soon = to_json(&alerts.due_soon)?;
    hide_outstanding(&mut overdue);
    hide_outstanding(&mut due_soon);
    Ok(json!({ "today": today, "overdue": overdue, "due_soon": due_soon }))
}

// AI clients get no bank detail. What was received on an invoice is shown
// only next to its `paid_at` (list_invoices, get_invoice), and that the bank
// took a payment back is never shown.

fn rows(list: &mut Value) -> impl Iterator<Item = &mut Value> {
    list.as_array_mut().into_iter().flatten()
}

fn hide_outstanding(invoices: &mut Value) {
    for row in rows(invoices) {
        remove(row, "outstanding");
    }
}

fn hide_reversal(invoice: &mut Value) {
    remove(invoice, "payment_reversed");
}

fn remove(object: &mut Value, key: &str) {
    if let Some(fields) = object.as_object_mut() {
        fields.remove(key);
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct InvoiceRef {
    /// Number (e.g. 20260001) or id (UUID).
    invoice: String,
}

fn get_invoice(ctx: &mut Context, arguments: Value) -> Outcome {
    let a: InvoiceRef = args(arguments)?;
    let id = service::invoices::find(&ctx.db, &a.invoice)?.id;
    let today = today(ctx)?;
    let mut detail = to_json(&service::queries::invoice_detail(&mut ctx.db, id, today)?)?;
    hide_reversal(&mut detail);
    Ok(detail)
}

fn get_invoice_email_text(ctx: &mut Context, arguments: Value) -> Outcome {
    let a: InvoiceRef = args(arguments)?;
    let id = service::invoices::find(&ctx.db, &a.invoice)?.id;
    to_json(&service::documents::email_text(&mut ctx.db, id)?)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SearchContactsArgs {
    #[serde(default)]
    query: String,
    limit: Option<u32>,
}

fn get_reminder_text(ctx: &mut Context, arguments: Value) -> Outcome {
    let a: InvoiceRef = args(arguments)?;
    let id = service::invoices::find(&ctx.db, &a.invoice)?.id;
    let today = today(ctx)?;
    to_json(&service::documents::reminder_text(&mut ctx.db, id, today)?)
}

fn search_contacts(ctx: &mut Context, arguments: Value) -> Outcome {
    let a: SearchContactsArgs = args(arguments)?;
    let contacts = service::queries::search_contacts(&mut ctx.db, &a.query, page_size(a.limit))?;
    Ok(json!({ "contacts": contacts }))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ContactIdArgs {
    id: i64,
}

fn get_contact(ctx: &mut Context, arguments: Value) -> Outcome {
    let a: ContactIdArgs = args(arguments)?;
    to_json(&service::queries::contact(&mut ctx.db, a.id)?)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AresArgs {
    ico: String,
}

fn lookup_company_in_ares(_ctx: &mut Context, arguments: Value) -> Outcome {
    let a: AresArgs = args(arguments)?;
    let found = ares::fetch(&a.ico)?;
    // The raw register response is evidence kept with a saved contact; the
    // model does not need it, and create_contact does not accept it.
    Ok(json!({
        "name": found.name,
        "ico": found.ico,
        "dic": found.dic,
        "address": found.address,
    }))
}

fn create_contact(ctx: &mut Context, arguments: Value) -> Outcome {
    // A patch on empty data: the same field set as update_contact, and no
    // way to pass ARES evidence (only a real lookup in the desktop app
    // stores it).
    let patch: ContactPatch = args(arguments)?;
    let data = patch.apply(ContactData::default());
    to_json(&service::contacts::create_contact(
        &mut ctx.db,
        ACTOR,
        data,
    )?)
}

#[derive(Debug, Deserialize)]
struct UpdateContactArgs {
    id: i64,
    #[serde(flatten)]
    patch: Value,
}

fn update_contact(ctx: &mut Context, arguments: Value) -> Outcome {
    let a: UpdateContactArgs = args(arguments)?;
    // Parsed separately because `deny_unknown_fields` does not work
    // together with `flatten`.
    let patch: ContactPatch = args(a.patch)?;
    to_json(&service::contacts::patch_contact(
        &mut ctx.db,
        ACTOR,
        a.id,
        patch,
    )?)
}

fn create_draft(ctx: &mut Context, arguments: Value) -> Outcome {
    let input: DraftInput = args(arguments)?;
    let today = today(ctx)?;
    to_json(&service::invoices::create_draft(
        &mut ctx.db,
        ACTOR,
        input,
        today,
    )?)
}

#[derive(Debug, Deserialize)]
struct UpdateDraftArgs {
    invoice: String,
    #[serde(flatten)]
    patch: Value,
}

fn update_draft(ctx: &mut Context, arguments: Value) -> Outcome {
    let a: UpdateDraftArgs = args(arguments)?;
    let patch: DraftPatch = args(a.patch)?;
    let id = service::invoices::find(&ctx.db, &a.invoice)?.id;
    let today = today(ctx)?;
    to_json(&service::invoices::update_draft(
        &mut ctx.db,
        ACTOR,
        id,
        patch,
        today,
    )?)
}

fn duplicate_invoice(ctx: &mut Context, arguments: Value) -> Outcome {
    let a: InvoiceRef = args(arguments)?;
    let id = service::invoices::find(&ctx.db, &a.invoice)?.id;
    let today = today(ctx)?;
    to_json(&service::invoices::duplicate(
        &mut ctx.db,
        ACTOR,
        id,
        today,
    )?)
}

fn request_issue(ctx: &mut Context, arguments: Value) -> Outcome {
    let a: InvoiceRef = args(arguments)?;
    let id = service::invoices::find(&ctx.db, &a.invoice)?.id;
    let today = today(ctx)?;
    let request = service::approvals::request_issue(&mut ctx.db, ACTOR, id, today)?;
    Ok(json!({
        "request": request,
        "next_step": "The user approves or rejects this in the Splatno desktop app \
            (Ke schválení). Until then the invoice stays a draft.",
    }))
}

fn page_size(limit: Option<u32>) -> u32 {
    limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT)
}

// --- schemas ----------------------------------------------------------------
//
// JSON Schema objects for `inputSchema`. Keep them in step with the argument
// structs above: `check_arguments` refuses whatever a schema does not allow,
// so a field missing here cannot be used, and serde refuses fields the
// structs do not know.

fn no_arguments() -> Value {
    json!({ "type": "object", "properties": {}, "additionalProperties": false })
}

fn limit_property() -> Value {
    json!({ "type": "integer", "minimum": 1, "maximum": MAX_LIMIT,
            "description": format!("Page size, default {DEFAULT_LIMIT}.") })
}

fn date_property(description: &str) -> Value {
    json!({ "type": "string", "format": "date", "description": description })
}

fn list_invoices_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "status": {
                "type": "string",
                "enum": InvoiceStatus::ALL.iter().map(|s| s.as_str()).collect::<Vec<_>>(),
            },
            "contact_id": { "type": "integer" },
            "issued_from": date_property("Issue date on or after (YYYY-MM-DD)."),
            "issued_to": date_property("Issue date on or before (YYYY-MM-DD)."),
            "limit": limit_property(),
            "offset": { "type": "integer", "minimum": 0, "maximum": u32::MAX },
        },
        "additionalProperties": false,
    })
}

fn invoice_ref_property() -> Value {
    json!({ "type": "string",
            "description": "Invoice number (e.g. 20260001) or id (UUID; drafts only have an id)." })
}

fn invoice_ref_schema() -> Value {
    json!({
        "type": "object",
        "properties": { "invoice": invoice_ref_property() },
        "required": ["invoice"],
        "additionalProperties": false,
    })
}

fn search_contacts_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "query": { "type": "string", "description": "Part of the name, or the start of the IČO." },
            "limit": limit_property(),
        },
        "additionalProperties": false,
    })
}

fn contact_id_schema() -> Value {
    json!({
        "type": "object",
        "properties": { "id": { "type": "integer" } },
        "required": ["id"],
        "additionalProperties": false,
    })
}

fn ares_schema() -> Value {
    json!({
        "type": "object",
        "properties": { "ico": { "type": "string", "description": "Czech IČO, 8 digits." } },
        "required": ["ico"],
        "additionalProperties": false,
    })
}

fn contact_properties() -> serde_json::Map<String, Value> {
    let properties = json!({
        "name": { "type": "string" },
        "ico": { "type": "string", "description": "Czech IČO, 8 digits." },
        "dic": { "type": "string", "description": "VAT ID, e.g. CZ12345678." },
        "address": {
            "type": "object",
            "properties": {
                "street": { "type": "string" },
                "city": { "type": "string" },
                "postal_code": { "type": "string" },
                "country": { "type": "string", "description": "ISO 3166-1 alpha-2, default CZ." },
            },
            "additionalProperties": false,
        },
        "email": { "type": "string" },
        "default_due_days": { "type": "integer", "minimum": 0,
                              "description": "Due days for this customer's invoices." },
        "language": { "type": "string", "enum": ["cs", "en"],
                      "description": "Language of this customer's invoices." },
    });
    match properties {
        Value::Object(map) => map,
        _ => serde_json::Map::new(),
    }
}

fn create_contact_schema() -> Value {
    json!({
        "type": "object",
        "properties": contact_properties(),
        "required": ["name"],
        "additionalProperties": false,
    })
}

fn update_contact_schema() -> Value {
    let mut properties = contact_properties();
    properties.insert("id".to_owned(), json!({ "type": "integer" }));
    json!({
        "type": "object",
        "properties": properties,
        "required": ["id"],
        "additionalProperties": false,
    })
}

fn line_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "description": { "type": "string" },
            "quantity": { "type": ["number", "string"], "format": "decimal",
                          "description": "Decimal, e.g. 1 or \"12.5\"." },
            "unit": { "type": "string", "description": "e.g. ks, h, měsíc. May be empty." },
            "unit_price": { "type": "integer",
                            "description": "Price per unit in minor units (haléře): 800 CZK is 80000." },
        },
        "required": ["description", "quantity", "unit_price"],
        "additionalProperties": false,
    })
}

/// Fields shared by create_draft and update_draft.
fn draft_properties() -> serde_json::Map<String, Value> {
    let properties = json!({
        "contact_id": { "type": "integer", "description": "Customer contact id." },
        "issue_date": date_property("Leave out to use the day the user approves issuing."),
        "taxable_supply_date": date_property("DUZP; leave out to use the issue date."),
        "due_days": { "type": "integer", "minimum": 0,
                      "description": "Days from issue to due date." },
        "language": { "type": "string", "enum": ["cs", "en"] },
        "note": { "type": "string", "description": "Printed below the lines." },
        "lines": { "type": "array", "items": line_schema(), "minItems": 1 },
    });
    match properties {
        Value::Object(map) => map,
        _ => serde_json::Map::new(),
    }
}

fn create_draft_schema() -> Value {
    json!({
        "type": "object",
        "properties": draft_properties(),
        "required": ["contact_id", "lines"],
        "additionalProperties": false,
    })
}

fn update_draft_schema() -> Value {
    let mut properties = draft_properties();
    properties.insert("invoice".to_owned(), invoice_ref_property());
    json!({
        "type": "object",
        "properties": properties,
        "required": ["invoice"],
        "additionalProperties": false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every `snake_case` name in backticks in the guide that looks like a
    /// tool (has an underscore and is not a field) must be a tool, so the
    /// guide never sends the model to one that does not exist.
    #[test]
    fn every_tool_the_guide_names_exists() {
        let fields = [
            "vat_rate",
            "issue_date",
            "due_days",
            "contact_id",
            "days_overdue",
            "draft_changed_since_request",
        ];
        let names: Vec<&str> = GUIDE
            .split('`')
            .skip(1)
            .step_by(2)
            .filter(|word| {
                word.contains('_')
                    && word.chars().all(|c| c.is_ascii_lowercase() || c == '_')
                    && !fields.contains(word)
            })
            .collect();
        assert!(names.len() >= 8, "{names:?}");
        for name in names {
            assert!(
                TOOLS.iter().any(|tool| tool.name == name),
                "the guide names `{name}`, which is no tool"
            );
        }
    }

    fn check(schema: Value, value: Value) -> Result<Value, String> {
        let mut value = value;
        match check_arguments(&schema, &mut value, "") {
            Ok(()) => Ok(value),
            Err(ToolError::Arguments(message)) => Err(message),
            Err(other) => panic!("{other:?}"),
        }
    }

    #[test]
    fn whole_numbers_with_a_decimal_point_are_integers() {
        let line = json!({ "description": "x", "quantity": 1.5, "unit_price": 800.0 });
        let given = json!({ "contact_id": 1.0, "lines": [line] });
        let read = check(create_draft_schema(), given).expect("valid");
        assert_eq!(read["contact_id"].to_string(), "1");
        assert_eq!(read["lines"][0]["unit_price"].to_string(), "800");
        assert_eq!(read["lines"][0]["quantity"].to_string(), "1.5");
    }

    #[test]
    fn a_refused_argument_is_named_with_the_rule() {
        let line = |quantity: Value, price: Value| {
            json!({ "contact_id": 1, "lines": [
                { "description": "x", "quantity": quantity, "unit_price": price }] })
        };
        for (schema, given, message) in [
            (
                list_invoices_schema(),
                json!({ "limit": 0 }),
                "`limit` must be at least 1",
            ),
            (
                list_invoices_schema(),
                json!({ "limit": 1000 }),
                "`limit` must be at most 100",
            ),
            (
                list_invoices_schema(),
                json!({ "issued_from": "2026-02-30" }),
                "`issued_from` must be an existing date written as YYYY-MM-DD",
            ),
            (
                list_invoices_schema(),
                json!({ "contact_id": "1" }),
                "`contact_id` must be of type integer",
            ),
            (
                update_draft_schema(),
                json!({ "invoice": "1", "lines": [] }),
                "`lines` must have at least 1 item(s)",
            ),
            (
                create_draft_schema(),
                line(json!("1,5"), json!(1)),
                "`lines[0].quantity` must be a decimal number such as 12.5",
            ),
            (
                create_draft_schema(),
                line(json!(1), json!(1.5)),
                "`lines[0].unit_price` must be of type integer",
            ),
            (
                create_contact_schema(),
                json!({ "name": "x", "language": "de" }),
                "`language` must be one of: cs, en",
            ),
            (
                contact_id_schema(),
                json!([]),
                "arguments must be of type object",
            ),
        ] {
            assert_eq!(
                check(schema, given).as_ref().err().map(String::as_str),
                Some(message)
            );
        }
    }

    #[test]
    fn tool_names_are_unique() {
        for (i, tool) in TOOLS.iter().enumerate() {
            assert!(
                TOOLS[i + 1..].iter().all(|other| other.name != tool.name),
                "{}",
                tool.name
            );
        }
    }
}
