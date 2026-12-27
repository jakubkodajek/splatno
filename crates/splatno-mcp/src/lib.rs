//! Splatno's local Model Context Protocol server, and connecting AI apps to
//! it.
//!
//! An AI app (Claude Desktop, Claude Code, Codex, Antigravity, ...) starts
//! the server as a child process and exchanges JSON-RPC 2.0 messages with
//! it, one per line, on stdin and stdout (MCP spec 2025-11-25, "Transports:
//! stdio",
//! <https://modelcontextprotocol.io/specification/2025-11-25/basic/transports>).
//! There is no network listener: the server lives exactly as long as the
//! AI app keeps the pipe open, and works on the same SQLite file as the
//! desktop app.
//!
//! Two programs serve it, with the same code: the desktop app itself
//! (`Splatno mcp`, no window; what [`assistants`] connects AI apps to, so
//! the installed app is all the user needs) and the CLI (`splatno mcp`).
//! This follows Jakub's Buzzdome and Tectora apps.
//!
//! Every tool calls `splatno_core::service` with `Actor::Mcp`, so the core
//! decides what an AI client may do: read, create and edit drafts and
//! contacts, and *request* issuing. Issuing, approving, deleting and marking
//! paid stay in the desktop app (`service::require_gui`).
//!
//! The protocol is small enough to implement by hand (initialize, ping,
//! tools/list, tools/call), which keeps the server synchronous and free of
//! an async runtime and an SDK dependency. See
//! `docs/adr/0002-mcp-stdio-by-hand.md`.
//!
//! stdout carries protocol messages only; diagnostics go to stderr
//! (required by the stdio transport).

pub mod assistants;
mod json_edit;
mod protocol;
mod tools;

use std::io::{self, BufRead, Read, Write};
use std::path::Path;

use anyhow::{Context as _, Result};
use chrono::NaiveDate;
use splatno_core::Database;

pub use protocol::handle_line;

/// The server's name in AI apps' settings (`mcpServers.splatno`).
pub const SERVER_NAME: &str = "splatno";
/// The argument that makes the Splatno desktop app (and the `splatno` CLI)
/// serve MCP instead of opening a window.
pub const MCP_ARG: &str = "mcp";

/// Everything a tool call needs: the open database and a clock.
pub struct Context {
    pub db: Database,
    /// Asked on every call, so a server left running past midnight uses the
    /// new date.
    pub today: fn() -> Result<NaiveDate>,
}

impl std::fmt::Debug for Context {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Context").finish_non_exhaustive()
    }
}

/// Opens the database at `path` and serves requests from stdin until it is
/// closed.
pub fn serve(path: &Path, today: fn() -> Result<NaiveDate>) -> Result<()> {
    let db = Database::open(path).with_context(|| format!("cannot open {}", path.display()))?;
    log(format_args!("serving {}", path.display()));
    let mut ctx = Context { db, today };
    let stdin = io::stdin().lock();
    let stdout = io::stdout().lock();
    run(&mut ctx, stdin, stdout)
}

/// One line for the AI app's log (stderr). `eprintln!` would end the server
/// when the app closed that stream.
pub(crate) fn log(line: std::fmt::Arguments<'_>) {
    let _ = writeln!(io::stderr(), "splatno mcp: {line}");
}

/// Longest message accepted, so a client cannot make the server buffer
/// without bound. Tool arguments are a few kilobytes at most.
const MAX_LINE_BYTES: u64 = 1024 * 1024;

/// The message loop, generic over the streams so tests can drive it.
pub fn run(ctx: &mut Context, mut input: impl BufRead, mut output: impl Write) -> Result<()> {
    let mut buffer = Vec::new();
    loop {
        buffer.clear();
        // Read at most one byte more than the limit, to tell "exactly at the
        // limit" from "too long".
        let read = (&mut input)
            .take(MAX_LINE_BYTES + 1)
            .read_until(b'\n', &mut buffer)
            .context("cannot read stdin")?;
        if read == 0 {
            return Ok(()); // the client closed stdin
        }
        let reply = if buffer.len() as u64 > MAX_LINE_BYTES && buffer.last() != Some(&b'\n') {
            skip_rest_of_line(&mut input)?;
            Some(protocol::too_long())
        } else {
            // Invalid UTF-8 becomes U+FFFD and then a JSON parse error,
            // instead of ending the server.
            let line = String::from_utf8_lossy(&buffer);
            if line.trim().is_empty() {
                continue;
            }
            handle_line(ctx, &line)
        };
        if let Some(reply) = reply {
            // `serde_json::to_string` never emits a raw newline, so one
            // message stays on one line as the transport requires.
            writeln!(output, "{reply}").context("cannot write stdout")?;
            output.flush().context("cannot write stdout")?;
        }
    }
}

/// Discards input up to and including the next newline.
fn skip_rest_of_line(input: &mut impl BufRead) -> Result<()> {
    loop {
        let chunk = input.fill_buf().context("cannot read stdin")?;
        if chunk.is_empty() {
            return Ok(());
        }
        if let Some(end) = chunk.iter().position(|b| *b == b'\n') {
            input.consume(end + 1);
            return Ok(());
        }
        let len = chunk.len();
        input.consume(len);
    }
}
