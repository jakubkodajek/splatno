# ADR-0002: Local MCP server over stdio, written by hand

- **Status:** Accepted on merge of the PR that adds it (Jakub asked for a local MCP connection on 2026-11-28)
- **Date:** 2026-11-28
- **Deciders:** Jakub

## Context
Jakub wants to work with Splatno from an AI client (Claude Desktop, Claude
Code): prepare drafts, ask what is unpaid, draft reminders, while issuing
and marking paid stay his. The core already has `Actor::Mcp` with
`request_issue` and GUI-only rules. The spec put the server in the CLI as
`splatno mcp`; it was deferred on 2026-11-02 and is now wanted, "local".

Constraints: no listening port or cloud service; build on Linux, Windows
and macOS; the core has no async runtime; code stays small and
hand-editable; every dependency passes `cargo deny`.

## Options considered
1. **Official Rust SDK (`rmcp`)** - complete protocol, follows new spec
   revisions; but it is async and brings `tokio` and macro-generated tool
   schemas into a synchronous CLI, plus a dependency that changes often.
2. **Hand-written JSON-RPC over stdio** - four methods (`initialize`,
   `ping`, `tools/list`, `tools/call`) in about 150 lines on `serde_json`,
   synchronous, no new dependencies; we must follow spec changes ourselves.
3. **HTTP transport** - would let remote clients connect, but opens a port
   and needs authentication; not wanted.

## Decision
Option 2. A tools-only stdio server is a small, stable subset of MCP, and
reading every protocol line in one file fits the "hand-editable" rule. The
tools are a table in `crates/splatno-mcp/src/tools.rs`, each calling one
service function with `Actor::Mcp`.

Update 2026-11-28: following Jakub's Buzzdome and Tectora apps, the server
moved into its own crate, `splatno-mcp`, so the desktop app itself can
serve it (`<exe> mcp`, no window) and connect AI apps from **Připojit AI**
without the user building the CLI. Editing Codex's `config.toml` without
losing comments needs `toml_edit` (MIT/Apache-2.0), the one new dependency.

## Consequences
- Positive: no async runtime, no MCP SDK (only the `ares-client` feature
  of our own core, `serde`, and later `toml_edit` for Codex settings); the whole
  protocol is reviewable in one place.
- Negative / risks: new spec revisions need manual work. MCP 2026-07-28
  drops the `initialize` handshake for `server/discover`; when clients
  move to it, add that method (the server already answers requests before
  `initialize`).
- Follow-ups: revisit `rmcp` if we ever need resources, prompts,
  sampling or HTTP.

## Sources
- MCP spec 2025-11-25, Lifecycle: https://modelcontextprotocol.io/specification/2025-11-25/basic/lifecycle
- MCP spec 2025-11-25, Transports (stdio): https://modelcontextprotocol.io/specification/2025-11-25/basic/transports
- MCP spec 2025-11-25, Tools: https://modelcontextprotocol.io/specification/2025-11-25/server/tools
- MCP 2026-07-28 changelog: https://modelcontextprotocol.io/specification/2026-07-28/changelog
