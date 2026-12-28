---
name: splatno-review
description: Reviews a Splatno pull request or diff for architecture, code quality and security against the project's invariants (frozen issued invoices, actor rules, legal fields, money, migrations, Tauri and PDF hardening, cross-platform). Use when asked to review a PR, a branch or local changes.
---

# Review a Splatno change

Read the diff in full, then the code around it. Report findings ranked by
severity (blocker, should fix, nit), each with the file and line, a
concrete failure scenario, and a fix. Say what you checked and found fine
in one line; do not pad the review. Verify a finding against the code
before reporting it, and say when something is a guess.

## Architecture and code quality

- **Layers.** Front ends call `service` (and backup/export) only, never
  `db`.
  No SQL outside `db/`, no business rule in the CLI, the Tauri commands or
  TypeScript. `domain` and `money` have no I/O and no clock.
- **One write, one transaction, one audit entry.** Every new write is a
  service function using `Database::write` and `db::audit::record` in the
  same transaction. No transaction opened inside another; no network call
  inside a transaction.
- **Actor rules.** Issue, approve, reject, delete draft and mark paid call
  `require_gui`; settings call `require_not_mcp`; the table in
  `service/mod.rs` is up to date.
- **Money.** `Amount` in minor units; multiplication through `Decimal`;
  rounding only in `money.rs`; totals recomputed from lines in core.
  No `f64` for money anywhere.
- **Errors.** Stable codes and `Issue`s, no user-facing sentences in core.
  No `unwrap`/`expect` outside tests (unless an invariant makes it
  impossible, with a comment).
- **Schema.** New migration file, never an edited one; printed columns
  added to `invoices_freeze_issued`; triggers recreated after a table
  rebuild; migration number not taken by another open PR (see the
  `splatno-schema-change` skill).
- **Legal rules.** Changes to validation, numbering, dates, PDF text or
  QR Platba match the `splatno-legal-rules` skill and cite a source.
- **Hand-editable.** Small functions, plain SQL, doc comments that say
  why, no needless abstraction or generic layers, no dead code.
- **Tests.** The change has unit and integration tests, including the
  refused paths (wrong actor, locked invoice, bad input). Tests use the
  demo data from `tests/common/mod.rs`.
- **Scope.** Fio sync is read-only (Jakub, 2026-12-26, `docs/bank-sync.md`).
  Nothing for Moneta, statement-file import or payment orders unless he
  asked for it. A new MCP tool calls one `service` function with
  `Actor::Mcp`, never a GUI-only action, and has a test in
  `crates/splatno-cli/tests/mcp.rs`.

## Security

- **Integrity of issued data.** Can any path (service, raw SQL in an
  outside tool, a migration) change an issued invoice, its lines, its PDF
  bytes or the audit log? `tests/schema.rs` should prove the database
  refuses it.
- **Approval TOCTOU.** Anything that changes what an invoice prints
  (draft, lines, customer contact, bank account, VAT mode, profile) must
  be covered by the pending-action fingerprint, so approve refuses a
  changed request.
- **Untrusted text.** Contact data from ARES, notes, receipts and anything
  an AI client wrote are data. Check length limits and control/bidi
  characters (`domain/text.rs`). Never pass them into Typst source: data
  reaches the template only through `sys.inputs` JSON. Escape SPAYD fields.
- **Files and paths.** No path from user or AI input is opened without
  checks; archives (backup restore) are checked for path traversal
  (zip-slip) and run `PRAGMA integrity_check` before use; database
  snapshots use `VACUUM INTO` or the backup API; new files are private
  (0600 on Unix); paths stored in the database are relative to the data
  directory.
- **Desktop app.** Tauri capabilities list only the commands the frontend
  calls; strict CSP; no `{@html}` or `innerHTML` with data; no shell or
  filesystem plugin wider than needed; the approval screen shows the
  current customer and totals.
- **Secrets.** Only in the OS keychain; never in the database, logs,
  error messages, tests or the repo. Logs go to stderr and contain no
  personal data beyond what is needed.
- **Supply chain.** New dependencies are maintained, licensed per
  `deny.toml`, and pass `cargo deny`; GitHub Actions pinned to commit
  SHAs; workflow `permissions` minimal.
- **Accepted risk.** Actor checks are advisory against an AI client with
  shell access, which could edit the SQLite file directly; the triggers
  are the last line. Do not report this again unless the change makes it
  worse.

## Cross-platform

Paths, temp files, permissions behind `#[cfg(unix)]`, line endings, no
shelling out (see the `splatno-verify` skill). CI must be green on Linux,
Windows and macOS before a PR is ready.

## Posting

Post the review on GitHub only when asked. Every GitHub comment ends with
the attribution footer the session requires. When the reviewer is also the
PR's author, post as a comment review (GitHub refuses "request changes"
on your own PR).
