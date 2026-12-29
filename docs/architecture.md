# Splatno architecture

A map of the codebase for a person or an AI agent that has never seen it:
what each part owns, which rules hold everywhere, and where to look next. The code
and its doc comments are the final word; when this file disagrees with
them, fix this file.

## What the app is

A local invoicing tool for one Czech sole trader. It issues invoices as
PDF/A files with a QR Platba code, keeps them unchanged for at least ten
years, shows what is invoiced, paid and overdue, and backs everything up. It can
read the movements of a Fio account to suggest which invoices were paid.
There is one user, no server, no listening port and no cloud sync.

## Three front ends, one core, one file

```text
apps/splatno-desktop (Tauri 2)   crates/splatno-cli (`splatno`)   crates/splatno-mcp (stdio)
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
  (`numbering.rs`), text limits (`text.rs`), totals (`totals.rs`), the
  obligations watchdog (`obligations/`: yearly tax and insurance parameters
  with sources, the estimate, the deadline calendar) and Czech public
  holidays (`holidays.rs`). No I/O,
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

AI requests (over MCP, `docs/mcp.md`) never issue: `request_issue` creates a
pending action that pins the draft's revision and a fingerprint of
everything it prints. Approving in the GUI runs the same issuing
transaction and refuses a draft that changed since the request
(`service/approvals.rs`). Issuing the draft from the editor instead closes
the open request in the same transaction (`superseded_by_direct_issue`).

Text that no embedded font can print (`domain/glyphs.rs`) and issue or
supply dates outside the years 2000 to 2100 are refused when a draft is
saved, when issuing is requested and when it is issued. A CZK total of
10 000 000 or more does not fit QR Platba: requesting and issuing refuse it with
the issue `qr_amount_too_large` (`check_qr_amount`); the draft can be saved. A draft that still
holds VAT rates after a switch to non-payer loses them wherever it is shown,
saved or issued (`drop_stale_vat` in `service/issuing.rs`).

Tags (`service/tags.rs`, migration `0005_tags.sql`) are the user's own
labels with an icon and a colour. They are never printed, so they sit
outside the immutability triggers: issued invoices can be tagged, and
tagging neither bumps a draft's `revision` nor touches the approval
fingerprint. Managing the tag list is a setting (refused for `Actor::Mcp`);
setting an invoice's tags is open to every actor.

Income is money received, on the day it arrived, not the total of paid
invoices (`domain/received.rs`). What was received and what is still owed is
derived on read from the status, `paid_at` and the linked bank movements,
because the status cannot go back when the bank reverses a payment
(`docs/bank-sync.md`, "How income is counted").

Bank sync (`service/bank.rs`, migration `0009_bank_sync.sql`,
`docs/bank-sync.md`; in progress) downloads Fio movements read-only and
suggests matches, which are computed on read and never stored. The request
runs between two short transactions, never inside one, on its own database
connection. Confirming a match is GUI-only: it links the movement and marks
the invoice paid on the booking day, or partially paid if less came, in one
transaction, changing no printed field. `Actor::Mcp` is refused everywhere in `service::bank`.

## Crates and folders

| Path | Owns | Notes |
| --- | --- | --- |
| `crates/splatno-core/src/money.rs` | `Amount` (i64 minor units), `Currency`, the one rounding rule | Multiply through `Decimal`, round here only. |
| `crates/splatno-core/src/domain/` | plain types and rules | No I/O. `text_enum!` (in `macros.rs`) for enums stored as text. |
| `crates/splatno-core/src/db/` | SQL per table group, `Database`, migrations | `migrations/NNNN_name.sql`, listed in `MIGRATIONS`. |
| `crates/splatno-core/src/service/` | use cases, actor checks, audit | The only API front ends call. `scheduled.rs` is all of `run-due`, for the CLI and for `splatno-desktop run-due`. |
| `crates/splatno-core/src/error.rs` | `Error` with `code()`, `Issue { code, field, line }`, `IssueCode` | Codes are a contract with the GUI. |
| `crates/splatno-core/src/paths.rs` | default data directory and database path | Per-user local data dir on each OS; on Windows outside the install folder. |
| `crates/splatno-core/src/output/` | SPAYD string (`spayd.rs`), QR SVG (`qr.rs`), PDF (`pdf/`), e-mail text, invoice-language formatting, English wording of error codes for the terminal and logs (`terminal.rs`) | `pdf/invoice.typ` is the one template; data arrives as JSON through `sys.inputs` (`pdf/view.rs`), and so does the customer's invoice design (`DesignView`, logo as bytes). A design picks layout, font, colours, logo and two texts, never which fields print (`docs/invoice-designs.md`). |
| `crates/splatno-core/src/backup/` | snapshots, manifest, retention, verify, restore (also over a damaged database, which is kept under another name) | The folder is set in Nastavení › Zálohy or with the CLI. See `docs/backups.md`. |
| `crates/splatno-core/src/export/` | full export: JSON of every table, CSV, document and design files | F22. A test fails when a new table is missing from `TABLES`. |
| `crates/splatno-core/src/ares.rs` | ARES response parsing; HTTPS client (blocking `ureq`) behind the `ares-client` feature | Never inside a write transaction. |
| `crates/splatno-core/src/bank/` | Fio request, status mapping and parser; the traits `Transport` and `SecretStore`; HTTPS client behind the `fio-client` feature | Never inside a transaction. The URL contains the token: never log it. |
| `crates/splatno-keychain` | `SecretStore` on the OS keychain (macOS, Windows, Linux Secret Service) | Used by the CLI and the desktop app, never by `splatno-mcp`. ADR-0003. |
| `crates/splatno-core/assets/fonts/` | Inter, Source Serif 4 and IBM Plex Mono (SIL OFL 1.1), embedded in the PDF | No system fonts, so rendering is deterministic. |
| `crates/splatno-core/tests/` | integration tests on real SQLite files | `common/mod.rs` builds a demo profile and contact. |
| `crates/splatno-cli` | `splatno` binary: `init`, `info`, `export-pdf`, `email-text`, `backup`, `export`, `run-due`, `recurring`, `obligations` (JSON), `design`, `bank` | stdout for output only; `run-due` is for the OS scheduler (`docs/scheduling.md`). |
| `apps/splatno-desktop/src-tauri` | Tauri 2 commands, one module per screen in `src/commands/`; `forms.rs` parses typed text into core input | Always `Actor::Gui`. A command needs `build.rs`, `generate_handler!` and `permissions/app.toml`. |
| `apps/splatno-desktop/src-tauri/src/updates.rs` | in-app updates: state, order of an install (download, backup, wait, install), checks of the address, the version and the notes; the Tauri updater plugin behind the trait `Source` | Release builds with a key only; Linux gets a link. An install closes the gate in `state.rs`, so no command works with the database meanwhile. Core keeps only the on/off setting. ADR-0004, `docs/releasing.md`. |
| `apps/splatno-desktop/src` | Svelte 5 + TypeScript screens; `lib/api.ts` is the only `invoke` caller; `lib/i18n/cs.ts` holds every string and the wording of core error codes | No business logic; colours from `styles/tokens.css`; strict CSP. |
| `deny.toml` | allowed licences, sources, advisories | `cargo deny check`. |
| `.github/workflows/release.yml` | builds, signs and drafts a release for a `v*` tag | `docs/releasing.md`; `scripts/test_release.py` runs its shell steps. |
| `.github/workflows/ci.yml` | fmt, clippy + test on 3 OS, MSRV, cargo-deny; weekly on main | Actions pinned to SHAs; docs-only PRs skip the Rust jobs; only main saves caches. |

## Invariants (do not break these)

1. **Issued invoices never change.** Printed columns of a non-draft
   invoice, its lines, its stored PDF and the audit log are protected by
   SQLite triggers (`0001_initial.sql`; `0010_no_replace.sql` closes
   `INSERT OR REPLACE` and `UPDATE OR REPLACE`, which delete a row without
   firing a delete trigger), so no `INSERT`, `UPDATE` or `DELETE` in an
   outside SQLite tool changes them. Someone who drops a trigger can;
   backup verification then reports `schema_mismatch`. Status only moves
   forward. Nothing issued is deleted.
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
| Check a change before a commit or PR | the commands in `AGENTS.md` | `splatno-verify` |
| Add or change a use case (anything that writes) | `service/`, `db/`, `domain/` | `splatno-use-case` |
| Change the database schema or a trigger | `db/migrations/`, `db/migrations.rs`, `tests/schema.rs` | `splatno-schema-change` |
| Invoice fields, VAT modes, numbering, dates, QR Platba, PDF text | `domain/validation.rs`, `vat.rs`, `numbering.rs` | `splatno-legal-rules` |
| Tax and insurance figures of a new year (obligations watchdog) | `domain/obligations/params.rs` ("How to add a year") | |
| Review a pull request (architecture and security) | the diff | `splatno-review`, or `review` for the multi-agent version |
| Build a whole feature with planning, tests and review | `memory/features.json` | `feature` |
| Change the invoice layout | `output/pdf/invoice.typ`, `output/pdf/view.rs`; per-customer looks in `domain/design.rs` (every layout must keep printing the legal fields, `tests/designs.rs`) | `splatno-legal-rules` for any printed text |
| Add a desktop screen or command | `apps/splatno-desktop/` (see its README) | `ux-audit` afterwards |

The skills are in `.claude/skills/<name>/SKILL.md`. Assistants that do not
load skills can read them as plain checklists.

## Testing layers

- Unit tests next to the code: rounding, numbering, IČO and account
  checksums, one validation case per legal-fields row.
- Integration tests in `crates/splatno-core/tests/`: issuing, approvals,
  schema triggers (`schema.rs` proves the database itself refuses changes),
  concurrency between two connections.
- Output tests (`tests/documents.rs`): SPAYD strings, QR, the stored PDF
  and its text extracted with `pdf-extract`, preview, export, e-mail text.
- Desktop frontend: `svelte-check --fail-on-warnings`, the WCAG contrast
  check of the design tokens, the order of the updater's answers
  (`scripts/check-updates.mjs`), the production build (CI `frontend` job).
- CI on every push to main, every PR (except docs-only ones) and weekly:
  rustfmt, clippy with `-D warnings`, tests on Linux, Windows and macOS,
  MSRV check, cargo-deny.

## Boundaries

- **Bank sync:** read-only Fio sync with payment matching is in M1 by
  Jakub's decision of 2026-12-26. Moneta, statement-file import and payment
  orders stay deferred; do not build them yet.
- **MCP:** the server (`crates/splatno-mcp`) runs as a stdio child process
  of the AI app, no port: the desktop app started as `<exe> mcp` (what
  **Nastavení → Připojit AI** writes into Claude Desktop, Codex and
  Antigravity settings, `splatno_mcp::assistants`) or `splatno mcp`. Its
  tools (`tools.rs`) call `service` with `Actor::Mcp`; GUI-only actions are
  neither listed nor allowed by core. ADR-0002 explains why the protocol is
  written by hand.
- **Network:** three calls only, all off the UI thread and outside any
  transaction: the ARES lookup (F2, `ares::fetch`), for an account the
  user connected the Fio API (`bank::fio`), and in a release build of the
  desktop app this repository's GitHub releases (updates, ADR-0004). No
  telemetry, no listening ports.
- **Secrets:** the Fio token lives only in the OS keychain
  (`splatno-keychain`), never in the database, files, logs or errors.
- **Languages:** UI in Czech and English, invoices in Czech or English
  (independent of the UI); code and docs in English.

## AI agent setup

How AI agents are instructed and checked in this repository:

- `AGENTS.md` holds the rules for every agent; `CLAUDE.md` imports it plus
  the always-loaded memory files.
- `memory/` is durable project memory (context, decisions, lessons,
  progress log, feature status); see `memory/README.md`.
- `.claude/agents/` defines nine subagents (planner, test-engineer,
  implementer, code-reviewer, security-reviewer, bug-hunter, ux-ui-reviewer,
  verifier, docs-keeper) and `.claude/skills/` the workflows and Splatno
  checklists. `scripts/sync_agents.py` generates the Codex and Copilot
  copies. The protocol is in `docs/agent-workflow.md`.
- `.claude/hooks/` block destructive commands, edits to secrets, lock
  files, generated agent files and migrations already on `main`; the CI
  `agent-config` job tests the hooks and the generated files.
