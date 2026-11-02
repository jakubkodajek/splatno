# Splatno architecture (for AI coding assistants)

A map of the codebase for an assistant that has never seen it: what each
part owns, which rules hold everywhere, and where to look next. The code
and its doc comments are the final word; when this file disagrees with
them, fix this file.

## What the app is

A local invoicing tool for one Czech sole trader. It issues invoices as
PDF/A files with a QR Platba code, keeps them unchanged for at least ten
years, shows what is invoiced, paid and overdue, and backs everything up.
There is one user, no server, no listening port and no cloud sync.

## Three front ends, one core, one file

```text
apps/splatno-desktop (Tauri 2)   crates/splatno-cli (`splatno`)   [later: `splatno mcp`, stdio]
   Actor::Gui                      Actor::Cli                        Actor::Mcp
        \                              |                               /
         \_____________ splatno_core::service (use cases) ____________/
                                       |
                         splatno_core::db (plain SQL, migrations)
                                       |
                    splatno_core::domain + money (pure rules)
                                       |
                        one SQLite file in WAL mode
```

- **`service` decides who may do what.** Each public function takes an
  `Actor`, runs in one write transaction (`Database::write`, `BEGIN
  IMMEDIATE`), validates, changes the data and calls `db::audit::record`.
  The actor table is at the top of `service/mod.rs`.
- **`db` stores.** One module per table group, each with plain SQL and a
  `from_row`. Functions take `&Connection`; inside a write that is the open
  transaction. Every open sets WAL, `synchronous = FULL`, foreign keys on
  and a 5 s busy timeout (`db/mod.rs`).
- **`domain` and `money` are pure.** Types, validation (`validation.rs`:
  `check_draft`, `check_issue`), VAT modes (`vat.rs`), IČO/DIČ checks
  (`tax_ids.rs`), bank account checks (`bank.rs`), numbering patterns
  (`numbering.rs`), text limits (`text.rs`), totals (`totals.rs`). No I/O,
  no clock: dates come in as arguments (`today: NaiveDate`).
- **Several processes share the file.** The GUI and the CLI (and later the
  MCP server and the OS scheduler running `splatno run-due`) may write at
  the same time. WAL plus `BEGIN IMMEDIATE` plus the busy timeout keep
  "database is locked" from ever reaching the user; `tests/concurrency.rs`
  checks it.

## Invoice lifecycle

Draft → issued → (partially) paid, or cancelled through a credit note.
Overdue is derived (an unpaid invoice past its due date), never stored;
`sent_at` is a timestamp, not a state.

Issuing (`service/issuing.rs`, `issue_in_transaction`) is one transaction:
check the legal fields for the VAT mode, allocate the number from the
year's series, snapshot supplier, customer and bank account, freeze dates
and totals, store the PDF bytes with their SHA-256 in `invoice_documents`,
write the audit entry. A failure rolls everything back, so the number
series stays gap-free.

AI requests (later, over MCP) never issue: `request_issue` creates a
pending action that pins the draft's revision and a fingerprint of
everything it prints. Approving in the GUI runs the same issuing
transaction and refuses a draft that changed since the request
(`service/approvals.rs`).

## Crates and folders

| Path | Owns | Notes |
| --- | --- | --- |
| `crates/splatno-core/src/money.rs` | `Amount` (i64 minor units), `Currency`, the one rounding rule | Multiply through `Decimal`, round here only. |
| `crates/splatno-core/src/domain/` | plain types and rules | No I/O. `text_enum!` (in `macros.rs`) for enums stored as text. |
| `crates/splatno-core/src/db/` | SQL per table group, `Database`, migrations | `migrations/NNNN_name.sql`, listed in `MIGRATIONS`. |
| `crates/splatno-core/src/service/` | use cases, actor checks, audit | The only API front ends call. |
| `crates/splatno-core/src/error.rs` | `Error` with `code()`, `Issue { code, field, line }`, `IssueCode` | Codes are a contract with the GUI. |
| `crates/splatno-core/src/paths.rs` | default data directory and database path | Per-user local data dir on each OS. |
| `crates/splatno-core/tests/` | integration tests on real SQLite files | `common/mod.rs` builds a demo profile and contact. |
| `crates/splatno-cli` | `splatno` binary | stdout for output only. |
| `apps/splatno-desktop` | Tauri 2 app | Joins the workspace when it lands. |
| `deny.toml` | allowed licences, sources, advisories | `cargo deny check`. |
| `.github/workflows/ci.yml` | fmt, clippy + test on 3 OS, MSRV, cargo-deny | Actions pinned to SHAs. |

## Invariants (do not break these)

1. **Issued invoices never change.** Printed columns of a non-draft
   invoice, its lines, its stored PDF and the audit log are protected by
   SQLite triggers (`0001_initial.sql`), so even an outside SQLite tool
   cannot change them. Status only moves forward. Nothing issued is
   deleted.
2. **Legal fields per VAT mode.** `check_issue` implements the legal-fields
   table one block per row; a non-payer can never store or print VAT.
3. **Numbers are unique and gap-free,** allocated inside the issue
   transaction; every pattern contains a year token so series never
   collide across years.
4. **One write = one service call = one transaction + one audit entry.**
5. **Actor rules live in core.** GUI-only actions call `require_gui`;
   settings call `require_not_mcp`. A front end cannot skip them.
6. **Approval matches what was requested.** A pending action pins the
   draft revision and the printed-content fingerprint; any change in
   between makes approve refuse.
7. **Money is integers.** Minor units in the database; `Decimal` only for
   multiplication; one rounding rule in `money.rs`. Totals are recomputed
   from lines in core, never taken from a front end.
8. **No sentences from core.** Errors are stable codes and field paths; the
   GUI words them in Czech and English.
9. **Schema is versioned.** `PRAGMA user_version` holds the schema version
   (see `db/migrations.rs` for how migrations map to versions);
   a file from a newer build is refused (`SchemaTooNew`); shipped
   migrations never change.
10. **No real personal or bank data** in code, tests, fixtures or docs.

## Where to change what

| Task | Start here | Skill |
| --- | --- | --- |
| Check a change before a commit or PR | the commands in `CLAUDE.md` | `splatno-verify` |
| Add or change a use case (anything that writes) | `service/`, `db/`, `domain/` | `splatno-use-case` |
| Change the database schema or a trigger | `db/migrations/`, `db/migrations.rs`, `tests/schema.rs` | `splatno-schema-change` |
| Invoice fields, VAT modes, numbering, dates, QR Platba, PDF text | `domain/validation.rs`, `vat.rs`, `numbering.rs` | `splatno-legal-rules` |
| Review a pull request (architecture and security) | the diff | `splatno-review` |

The skills are in `.claude/skills/<name>/SKILL.md`. Assistants that do not
load skills can read them as plain checklists.

## Testing layers

- Unit tests next to the code: rounding, numbering, IČO and account
  checksums, one validation case per legal-fields row.
- Integration tests in `crates/splatno-core/tests/`: issuing, approvals,
  schema triggers (`schema.rs` proves the database itself refuses changes),
  concurrency between two connections.
- Golden files for SPAYD strings and extracted PDF text when the PDF work
  lands.
- CI on every push and PR: rustfmt, clippy with `-D warnings`, tests on
  Linux, Windows and macOS, MSRV check, cargo-deny.

## Boundaries

- **Deferred by Jakub (2026-11-02):** bank sync (Fio, statement import,
  matching) and MCP tools. The spec describes them; do not build them yet.
- **Network:** the core makes no network calls yet. The only planned one
  for now is the ARES lookup (F2). No telemetry, no listening ports.
- **Languages:** UI in Czech and English, invoices in Czech or English
  (independent of the UI); code and docs in English.
