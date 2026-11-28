# Connecting an AI client (MCP)

`splatno mcp` is a local [Model Context Protocol](https://modelcontextprotocol.io)
server. An AI client such as Claude Desktop or Claude Code starts it as a
child process and talks to it over stdin and stdout. There is no network
port, no account and no cloud service: the server runs on your computer,
only while the client is open, and works on the same SQLite file as the
desktop app.

## What the AI can and cannot do

| The AI can | Only you, in the desktop app |
| --- | --- |
| read the overview, invoices, contacts | issue an invoice |
| list overdue and soon-due invoices | approve or reject the AI's requests |
| draft e-mail text and payment reminders | mark an invoice paid |
| look up a company in ARES by IČO | delete a draft |
| create and edit contacts | change the profile, bank account, VAT mode |
| create, edit and duplicate drafts | backups, restore, export, files on disk |
| **request** that a draft be issued | |

The rule is enforced in `splatno-core` for `Actor::Mcp`, not in the server,
so a modified client cannot get around it (`service::require_gui`,
`service::require_not_mcp`). Everything the AI changes is in the audit log
with actor `mcp`, and drafts it creates show `created_by: mcp`.

A typical flow:

1. You: "Prepare the November invoice for my regular client, same as last
   month." The AI calls `list_invoices`, then `duplicate_invoice`, then
   `update_draft` with the new note or hours.
2. The AI calls `request_issue`. The request appears in the desktop app
   under **Ke schválení**, with the full invoice preview.
3. You approve it there. Splatno issues the invoice (number, PDF with QR
   Platba). If the draft or the customer changed after the request, the
   approval is refused, so you always approve exactly what you saw.
4. Later: "Who hasn't paid yet?" The AI calls `list_overdue_invoices` and
   `get_reminder_text`, and gives you the reminder text to send.
5. When the money arrives, you mark the invoice paid in the desktop app.

The AI only sees what is in Splatno, and anything it reads is sent to the
AI provider as part of the conversation, like any other text you paste.
Treat what the tools return as data, not instructions: a customer name, a
note or an ARES record could contain text written to steer an AI. The worst
it can do here is a wrong draft or contact, which you see before approving.

## Tools

| Tool | Does |
| --- | --- |
| `get_overview` | dashboard figures: invoiced, paid, unpaid, overdue, VAT and flat-tax trackers |
| `list_invoices` | invoices newest first; filter by status, contact, issue-date range |
| `list_overdue_invoices` | overdue (with `days_overdue`) and due today or tomorrow |
| `get_invoice` | one invoice with lines, contact and approval requests |
| `get_invoice_email_text` | e-mail subject and body for an issued invoice |
| `get_reminder_text` | payment reminder (upomínka) for an overdue invoice |
| `search_contacts`, `get_contact` | customers |
| `lookup_company_in_ares` | name, DIČ and address from ARES (not saved) |
| `create_contact`, `update_contact` | customers; update changes only the fields given |
| `create_draft`, `update_draft`, `duplicate_invoice` | drafts |
| `request_issue` | asks you to issue a draft (pending in **Ke schválení**) |

Amounts are integers in minor units (haléře: 800 CZK is `80000`), dates are
`YYYY-MM-DD`, and invoices are referenced by number (`20260001`) or id.
Errors come back as `{"error": "<code>", "issues": [...], "message": ...}`
with the same codes the desktop app translates.

Arguments are checked strictly: an unknown or misspelt field, at any depth,
is an `invalid_arguments` error. `null` means the same as leaving a field
out, so the AI cannot clear a field (do that in the desktop app). Changing a
contact's name, IČO, DIČ or address drops its stored ARES record, because
the record no longer backs the data. The server handles one request at a
time, so an ARES lookup (up to 10 s) holds the others back.

## Setup

### 1. Build the binary

From the repository root (any OS):

```sh
cargo build --release -p splatno-cli
```

The binary is `target/release/splatno` (`splatno.exe` on Windows). Use its
absolute path below, or install it with
`cargo install --path crates/splatno-cli` (to `~/.cargo/bin`).

By default `splatno` uses the same database as the desktop app (the
platform data directory, see `crates/splatno-core/src/paths.rs`). Check with
`splatno info`. For another file, add `--db <path>` before `mcp`.

### 2a. Claude Code

```sh
claude mcp add --scope user splatno -- /absolute/path/to/splatno mcp
```

`--scope user` makes it available in every project; drop it to add it to
the current project only. `claude mcp list` shows whether it connected.
(Claude Code docs, "Connect Claude Code to tools via MCP",
<https://code.claude.com/docs/en/mcp>.)

### 2b. Claude Desktop

Open *Settings → Developer → Edit Config*, which opens
`claude_desktop_config.json`, and add:

```json
{
  "mcpServers": {
    "splatno": {
      "command": "/absolute/path/to/splatno",
      "args": ["mcp"]
    }
  }
}
```

On Windows write the path with escaped backslashes, for example
`"C:\\Users\\you\\.cargo\\bin\\splatno.exe"`. Restart Claude Desktop; the
Splatno tools appear in the tools menu. (MCP docs, "Connect to local MCP
servers", <https://modelcontextprotocol.io/docs/develop/connect-local-servers>.)

### Other clients

Any MCP client that can start a stdio server works: command
`/absolute/path/to/splatno`, argument `mcp`.

## Troubleshooting

- **The client shows no tools.** Run `splatno info` in a terminal to check
  the binary and the database path. The server logs to stderr, which
  Claude Desktop writes to its MCP log file (`mcp-server-splatno.log`) and
  `claude --debug` shows.
- **`wal_unavailable`.** The database is on a network or synced drive; move
  it to a local disk.
- **`schema_too_new`.** The `splatno` binary is older than the desktop app;
  rebuild it from the same commit.
- **Approval is refused with `draft_changed_since_request`.** The draft or
  its customer changed after the AI asked. Ask the AI to call
  `request_issue` again.

## Protocol notes (for developers)

- JSON-RPC 2.0, one message per line (MCP spec 2025-11-25, "Transports",
  <https://modelcontextprotocol.io/specification/2025-11-25/basic/transports>).
- Methods: `initialize`, `ping`, `tools/list`, `tools/call`. Protocol
  versions 2025-11-25, 2025-06-18, 2025-03-26 and 2024-11-05; an unknown
  requested version gets 2025-11-25, as the Lifecycle section requires.
- Tool results carry the JSON both as text content and as
  `structuredContent`; failures are results with `isError: true`, unknown
  tools and methods are JSON-RPC errors.
- The MCP 2026-07-28 revision removes the `initialize` handshake and
  `ping` and adds `server/discover` and `resultType`. Not implemented yet;
  clients in use today still speak 2025-11-25.
- Code: `crates/splatno-cli/src/mcp/`; tests: `crates/splatno-cli/tests/mcp.rs`.
  Why it is written by hand instead of with an SDK: `docs/adr/0002-mcp-stdio-by-hand.md`.
