# Splatno

Local-first invoicing for one Czech sole trader (OSVČ): the repository
owner (Jakub). A Rust core, a `splatno` CLI and a Tauri 2 desktop app
share one SQLite file. Built for his own use and never distributed; at most
the source is published as open source (MIT).

The top priority is an invoice PDF with a QR Platba code that is legally
correct and never changes after it is issued.

## Status and scope

Milestone M1 (MVP) is in progress. Scope decided by Jakub on 2026-11-02:

- **Deferred:** bank sync (Fio API, statement import, payment matching) and
  the MCP server tools. Do not build them, and do not add dependencies for
  them, until Jakub says so. Keep the core ready for them (the `Actor::Mcp`
  rules stay).
- **In:** profile, contacts (ARES), drafts, issuing with PDF/A and QR Platba
  (Typst), mark paid by hand, dashboard, backups, export, recurring
  templates (F16, pulled forward), desktop app.
- **Not needed now:** expenses (F18), because flat-rate expenses need no
  expense records for the income-tax return.

Requirements have IDs F1..F25 in Jakub's specification (a document outside
the repository; ask him for it if a task needs a requirement's text). When
a decision here and the spec disagree, this file wins, because it holds the
later decisions.

## Stack

- Rust workspace, edition 2024, MSRV in `Cargo.toml` (`rust-version`; the
  CI `msrv` job checks it). Typst 0.15 needs a newer MSRV: the PDF work bumps
  both together.
- `splatno-core`: domain, money, validation, numbering, SQLite through
  `rusqlite` (bundled), use cases. No UI, no async runtime.
- `splatno-cli`: the `splatno` binary (`splatno --help` lists its
  subcommands). Stdout carries only command output; diagnostics go to
  stderr, so a future `mcp` subcommand can own stdout.
- `apps/splatno-desktop`: Tauri 2 app. Its Rust commands call
  `splatno_core::service` with `Actor::Gui`; the TypeScript frontend only
  draws and asks. It is a workspace member, so building the workspace on
  Linux needs the WebKitGTK libraries (`TAURI_LINUX_DEPS` in CI) and a built
  frontend (`npm ci && npm run build` in `apps/splatno-desktop`).
- PDFs: Typst as a library (`typst` + `typst-pdf`), one template, bundled
  fonts, PDF/A, data passed through `sys.inputs` as JSON.

## Commands

From the repository root. CI (`.github/workflows/ci.yml`) runs the same on
Linux, Windows and macOS.

| task | command |
| --- | --- |
| format | `cargo fmt --all` |
| format check (CI) | `cargo fmt --all --check` |
| lint | `cargo clippy --workspace --all-targets --all-features --locked -- -D warnings` |
| test | `cargo test --workspace --all-features --locked` |
| one test file | `cargo test -p splatno-core --test issuing` |
| dependency audit | `cargo deny check advisories bans licenses sources` (needs `cargo-deny`) |
| MSRV check | `cargo +<rust-version> check --workspace --all-targets --locked` |
| create a database | `cargo run -p splatno-cli -- --db ./x.db init` |
| inspect a database | `cargo run -p splatno-cli -- --db ./x.db info` |

`--locked` means `Cargo.lock` must already match; after adding a dependency
run a plain `cargo build` once and commit the lock file.

## Layout

```
crates/splatno-core/src/
  money.rs              Amount in minor units; every rounding rule
  domain/               plain types and rules, no I/O (validation.rs, vat.rs, ...)
  db/                   one module per table group, plain SQL, from_row
  db/migrations/        schema as numbered .sql files
  service/              use cases: one transaction + audit entry each
  error.rs              Error with stable codes, Issue { code, field, line }
crates/splatno-core/tests/   integration tests against real SQLite files
crates/splatno-cli/          the `splatno` binary
apps/splatno-desktop/        Tauri 2 app
```

The architecture, its invariants and where to change what:
`.claude/ARCHITECTURE.md`. Task checklists: `.claude/skills/splatno-*`.
`AGENTS.md` points other assistants here.

## Rules

- **Issued means frozen.** Only drafts change. Issuing allocates the number,
  snapshots supplier and customer, renders the PDF and freezes every printed
  field in one transaction. SQLite triggers enforce it too; never weaken a
  trigger to make a feature work. Corrections are credit notes.
- **Legal fields per VAT mode.** Issuing refuses an invoice that misses a
  field its VAT mode requires, and a non-payer invoice can never hold VAT.
  See the `splatno-legal-rules` skill before touching validation, numbering,
  dates, QR Platba or the PDF text.
- **Layers call downwards only:** front ends → `service` → `db` →
  `domain`/`money`. Front ends (desktop app, CLI) call `service` (and the
  backup/export modules) only, never `db` and never SQL; a read a front end
  needs is a small service function. Totals and rounding are
  computed only in core.
- **Every write is a service function:** one `BEGIN IMMEDIATE` transaction
  that validates, changes the data and writes the audit log.
- **Actors.** Issue, approve, reject, delete draft and mark paid are
  `Actor::Gui` only (`service::require_gui`); settings refuse `Actor::Mcp`.
  The check lives in core, not in a front end.
- **Errors are codes, not sentences.** Core returns `Error::code()` and
  `Issue`s; the GUI words them in Czech and English.
- **Schema changes are new migration files.** Never edit a migration that
  is on main.
- **Cross-platform.** Code builds and tests pass on Linux, Windows and
  macOS. Use `std::path`, `directories` and `tempfile`; no hard-coded `/`,
  no shelling out, no Unix-only APIs without a Windows branch.
- **No real data in the repo.** Tests, fixtures and screenshots use a
  generated demo profile, never a real IČO, name or account number. The
  database, backups and generated PDFs are gitignored.
- **Secrets** (later: Fio token, SMTP password) only in the OS keychain,
  never in the database, a file or the repo.
- **Dependencies** must pass `cargo deny` (licences in `deny.toml`). GitHub
  Actions are pinned to full commit SHAs with the tag in a comment.
- **Hand-editable code.** Plain SQL, small modules, doc comments that say
  why. Cite the law or the doc behind every legal rule in a comment; mark
  conventions without a source as such.
- **Language.** Jakub writes in Czech. Code, comments, commits, docs and
  identifiers are in English; Czech legal terms may appear in parentheses
  (neplátce DPH, DUZP).
- Commit or push only when asked, on a feature branch, and open a pull
  request against `main`. Never force-push `main`.
