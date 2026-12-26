//! JSON-RPC 2.0 framing and the MCP methods this server answers.
//!
//! Methods (MCP spec 2025-11-25, "Lifecycle" and "Tools",
//! <https://modelcontextprotocol.io/specification/2025-11-25/basic/lifecycle>,
//! <https://modelcontextprotocol.io/specification/2025-11-25/server/tools>):
//!
//! - `initialize`: version negotiation and capabilities.
//! - `ping`: empty result.
//! - `tools/list`, `tools/call`: see [`super::tools`].
//!
//! Notifications (messages without an `id`, such as
//! `notifications/initialized`) get no reply. Requests are served even
//! before `initialize`; the server keeps no session state, so there is
//! nothing to protect by refusing them.

use serde_json::{Value, json};

use super::Context;
use super::tools;

/// Protocol revisions this server speaks, newest first. The tools-only
/// subset it uses (text content, `isError`, `structuredContent`,
/// annotations) is the same in all of them, except that older clients
/// ignore `structuredContent` and annotations.
pub const SUPPORTED_VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

// JSON-RPC 2.0 error codes (<https://www.jsonrpc.org/specification#error_object>).
const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;

/// What the model is told about this server when it connects.
const INSTRUCTIONS: &str = "\
Splatno is the user's local invoicing app (Czech sole trader, VAT non-payer). \
Call splatno_guide before anything else. \
You may read invoices, contacts and the overview, create and edit contacts and \
draft invoices, and request that a draft be issued. You cannot issue, delete, \
approve or mark invoices paid: the user does that in the Splatno desktop app, \
where your issue requests wait in the 'Ke schválení' (approvals) section. \
Amounts are integers in minor units (haléře): 800 CZK is 80000. Dates are \
YYYY-MM-DD. An invoice is referenced by its number (e.g. 20260001) or its id \
(UUID; drafts have no number). Errors carry a stable `error` code and, for \
validation, a list of `issues` with the field that is wrong.";

/// Handles one line from the client. Returns the reply to write, or `None`
/// for a notification or a response (which need none).
pub fn handle_line(ctx: &mut Context, line: &str) -> Option<String> {
    let message: Value = match serde_json::from_str(line) {
        Ok(value) => value,
        Err(err) => return Some(error(&Value::Null, PARSE_ERROR, &err.to_string())),
    };
    handle_message(ctx, &message)
}

/// The reply to a line longer than the server accepts.
pub fn too_long() -> String {
    error(&Value::Null, INVALID_REQUEST, "message too long")
}

fn handle_message(ctx: &mut Context, message: &Value) -> Option<String> {
    let Some(object) = message.as_object() else {
        // Batches were removed from MCP in 2025-06-18 (changelog,
        // <https://modelcontextprotocol.io/specification/2025-06-18/changelog>).
        return Some(error(
            &Value::Null,
            INVALID_REQUEST,
            "expected one JSON-RPC object per line (batches are not supported)",
        ));
    };
    let id = object.get("id").cloned();
    if object.contains_key("result") || object.contains_key("error") {
        // A response; this server sends no requests, so there is nothing to
        // match it with, and responses never get a reply.
        return None;
    }
    let Some(method) = object.get("method").and_then(Value::as_str) else {
        // A response to a request we never send, or garbage. Only reply if
        // there is an id to reply to.
        return id.map(|id| error(&id, INVALID_REQUEST, "missing method"));
    };
    // Without an id it is a notification: act on none of them, reply never.
    let id = id?;
    let params = object.get("params").cloned().unwrap_or(Value::Null);

    let result = match method {
        "initialize" => Ok(initialize(&params)),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tools::definitions() })),
        "tools/call" => call_tool(ctx, &params),
        _ => Err((METHOD_NOT_FOUND, format!("unknown method {method:?}"))),
    };
    Some(match result {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }).to_string(),
        Err((code, message)) => error(&id, code, &message),
    })
}

/// "If the server supports the requested protocol version, it MUST respond
/// with the same version. Otherwise, the server MUST respond with another
/// protocol version it supports" (spec 2025-11-25, Lifecycle).
fn initialize(params: &Value) -> Value {
    let requested = params.get("protocolVersion").and_then(Value::as_str);
    let version = requested
        .and_then(|v| SUPPORTED_VERSIONS.iter().find(|s| **s == v))
        .unwrap_or(&SUPPORTED_VERSIONS[0]);
    json!({
        "protocolVersion": version,
        "capabilities": { "tools": { "listChanged": false } },
        "serverInfo": {
            "name": "splatno",
            "title": "Splatno",
            "version": env!("CARGO_PKG_VERSION"),
        },
        "instructions": INSTRUCTIONS,
    })
}

fn call_tool(ctx: &mut Context, params: &Value) -> Result<Value, (i64, String)> {
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .ok_or((INVALID_PARAMS, "missing tool name".to_owned()))?;
    let arguments = match params.get("arguments") {
        None | Some(Value::Null) => json!({}),
        Some(value) => value.clone(),
    };
    // An unknown tool is a protocol error; a tool that fails is a result
    // with `isError` the model can read (spec 2025-11-25, Tools, "Error
    // Handling").
    let outcome = tools::call(ctx, name, arguments)
        .ok_or_else(|| (INVALID_PARAMS, format!("unknown tool {name:?}")))?;
    Ok(match outcome {
        Ok(value) => tool_result(value, false),
        Err(err) => tool_result(err.to_json(), true),
    })
}

/// The same JSON as text (for every client) and as `structuredContent`
/// (for clients from 2025-06-18 on).
fn tool_result(value: Value, is_error: bool) -> Value {
    json!({
        "content": [{ "type": "text", "text": value.to_string() }],
        "structuredContent": value,
        "isError": is_error,
    })
}

fn error(id: &Value, code: i64, message: &str) -> String {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message },
    })
    .to_string()
}
