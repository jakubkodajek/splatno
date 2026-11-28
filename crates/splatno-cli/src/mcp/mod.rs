//! `splatno mcp`: a local Model Context Protocol server over stdio.
//!
//! An AI client (Claude Desktop, Claude Code, ...) starts this process and
//! exchanges JSON-RPC 2.0 messages with it, one per line, on stdin and
//! stdout (MCP spec 2025-11-25, "Transports: stdio",
//! <https://modelcontextprotocol.io/specification/2025-11-25/basic/transports>).
//! There is no network listener: the server lives exactly as long as the
//! client keeps the pipe open, and works on the same SQLite file as the
//! desktop app.
//!
//! Every tool calls `splatno_core::service` with [`Actor::Mcp`], so the core
//! decides what an AI client may do: read, create and edit drafts and
//! contacts, and *request* issuing. Issuing, approving, deleting and marking
//! paid stay in the desktop app (`service::require_gui`).
//!
//! The protocol is small enough to implement by hand (initialize, ping,
//! tools/list, tools/call), which keeps the CLI synchronous and free of an
//! async runtime and an SDK dependency. See `docs/adr/0002-mcp-stdio-by-hand.md`.
//!
//! stdout carries protocol messages only; diagnostics go to stderr
//! (required by the stdio transport).

mod protocol;
mod tools;

use std::io::{self, BufRead, Write};
use std::path::Path;

use anyhow::{Context as _, Result};
use chrono::NaiveDate;
use splatno_core::Database;

pub use protocol::handle_line;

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

/// Serves requests from stdin until it is closed.
pub fn serve(path: &Path, today: fn() -> Result<NaiveDate>) -> Result<()> {
    let db = crate::open(path)?;
    eprintln!("splatno mcp: serving {}", path.display());
    let mut ctx = Context { db, today };
    let stdin = io::stdin().lock();
    let stdout = io::stdout().lock();
    run(&mut ctx, stdin, stdout)
}

/// The message loop, generic over the streams so tests can drive it.
pub fn run(ctx: &mut Context, input: impl BufRead, mut output: impl Write) -> Result<()> {
    for line in input.lines() {
        let line = line.context("cannot read stdin")?;
        if line.trim().is_empty() {
            continue;
        }
        if let Some(reply) = handle_line(ctx, &line) {
            // `serde_json::to_string` never emits a raw newline, so one
            // message stays on one line as the transport requires.
            writeln!(output, "{reply}").context("cannot write stdout")?;
            output.flush().context("cannot write stdout")?;
        }
    }
    Ok(())
}
