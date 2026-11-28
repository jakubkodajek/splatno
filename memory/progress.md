# Progress log

Append-only. Newest entry at the bottom. Read the last 2-3 entries at
session start.

Template:

```
## YYYY-MM-DD - <task-slug>
- Done: what changed (commits, PR)
- State: checks green/red; branch name
- Next: the single next concrete step
- Blockers / open questions:
```

## 2026-11-03 - m1-foundation (reconstructed from git history)
- Done: core domain and storage (PR #1), recurring templates F16 (#2),
  backups and export F21/F22 (#3), PDF/A + QR Platba on issue F4/F8 (#4,
  #5), desktop app with dashboard and ARES lookup (#6), CLI reads through
  services, CI on three OS with MSRV and cargo-deny.
- State: main green in CI as of PR #6.
- Next: remaining M1 items in `features.json` with `"passes": false`.
- Blockers / open questions: none recorded.

## 2026-11-28 - mcp-server
- Done: `splatno mcp`, a hand-written MCP stdio server in
  `crates/splatno-cli/src/mcp/` (ADR-0002) with 15 tools over `service`
  and `Actor::Mcp`: read overview/invoices/contacts, overdue and reminder
  text (from PR #11), ARES lookup, create/update contacts and drafts,
  duplicate, request_issue. No GUI-only action is exposed. Setup guide
  `docs/mcp.md`; scope docs no longer call MCP deferred.
- State: branch claude/project-thread-3nop96, stacked on
  claude/overdue-reminders (#11 -> #10 -> #9). Core + CLI tests, clippy
  and fmt pass locally; CI does not run (Actions billing).
- Next: Jakub tries it in Claude Desktop/Code on his database; then flip
  the `MCP` item in `features.json` (status is Jakub's to change).
- Blockers / open questions: MCP 2026-07-28 (stateless, `server/discover`)
  not implemented; add when clients require it.

## 2026-11-28 - mcp-connect-ai (follows mcp-server, same branch)
- Done: as in Jakub's Buzzdome and Tectora, the desktop app itself is the
  MCP server (`<exe> mcp`, no window). The server moved to its own crate
  `crates/splatno-mcp` (served by the desktop app and `splatno mcp`).
  `splatno_mcp::assistants` (ported from Tectora) adds the `splatno`
  entry to Claude Desktop, Codex (`toml_edit`) and Antigravity settings;
  **Nastavení → Připojit AI** shows each app's state with a Připojit
  button, plus a copyable `claude mcp add` command and JSON. New tool
  `splatno_guide` (16 tools).
- State: branch claude/project-thread-3nop96 (PR #12). Checks run
  locally; CI does not run (Actions billing).
- Next: Jakub connects Claude Desktop from the app on macOS and tries a
  request; then flip the `MCP` item in `features.json`.
- Blockers / open questions: MCP 2026-07-28 not implemented.
