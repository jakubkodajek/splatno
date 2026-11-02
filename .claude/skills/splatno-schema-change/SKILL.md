---
name: splatno-schema-change
description: Changes Splatno's SQLite schema safely with a new numbered migration, keeps the immutability triggers covering every printed column, and tests that the database itself refuses forbidden changes. Use for any new table, column, index or trigger in crates/splatno-core/src/db/migrations.
---

# Change the database schema

The database holds invoices that must stay unchanged and readable for at
least ten years, and several processes open the same file. Old files must
upgrade cleanly, and an issued invoice must stay frozen even for someone
editing the file in an outside SQLite tool.

## Rules

- **Add, never edit.** A schema change is a new file
  `crates/splatno-core/src/db/migrations/NNNN_short_name.sql`, appended to
  `MIGRATIONS` in `db/migrations.rs`. A migration that is on `main` never
  changes, because databases that already ran it would not run it again.
  `PRAGMA user_version` holds the schema version; follow the scheme and
  the test described in `db/migrations.rs` for how a file gets its version
  (it is changing from list position to explicit version numbers).
- **Coordinate numbers.** Parallel branches may each want the next
  number. Check open pull requests for migrations before picking one, and
  say in the PR which number you took.
- **All in one transaction.** `migrations::run` applies pending files
  under `BEGIN IMMEDIATE`, so do not put `BEGIN`/`COMMIT` or `PRAGMA
  foreign_keys` in a migration file.
- **SQLite limits.** `ALTER TABLE` can add a column (with a constant
  default) or rename; dropping or retyping a column needs the documented
  12-step table rebuild (create new, copy, drop, rename;
  <https://www.sqlite.org/lang_altertable.html>). A rebuild drops the
  table's triggers: recreate every one of them in the same migration.
- **Money** columns are `INTEGER` minor units named `*_minor`; dates are
  ISO-8601 `TEXT`; enums are `TEXT` with a `CHECK (... IN (...))` that
  matches the `text_enum!` values; identifiers from outside are `TEXT`.
- **Strict constraints.** `NOT NULL`, `CHECK`, `UNIQUE` and foreign keys
  in the schema, not only in Rust.

## Immutability triggers (do not weaken)

`0001_initial.sql` has triggers that refuse: changes to printed columns
of a non-draft invoice (`invoices_freeze_issued`), backward status moves
(`invoices_status_forward_only`), deleting an issued invoice, any change
to lines of a non-draft invoice, updating or deleting a stored PDF
(`invoice_documents_*`), changing a decided pending action, and any
update or delete in `audit_log`.

- A **new column that an invoice prints** (or that identifies it) must
  join `invoices_freeze_issued`: `DROP TRIGGER` and `CREATE TRIGGER` it
  again in your migration with the full column list plus the new one.
- A **new status** must be added to `invoices_status_forward_only` the
  same way.
- A **new table** that holds issued data (documents, payments, credit
  notes) gets its own no-update / no-delete triggers.
- Trigger errors start with a stable code (`RAISE(ABORT, 'invoice_locked:
  ...')`) so core can map them.

## Tests

- `crates/splatno-core/tests/schema.rs`: a test that opens a file at the
  previous version and migrates it, and for each new trigger a test that
  runs raw SQL against an issued invoice and expects it to fail.
- Run the whole suite: integration tests open real files, so a broken
  migration shows up everywhere.

## Code that reads the schema

Update the `db/` module's SQL and `from_row`, the domain type, and any
snapshot or fingerprint that must include the new field
(`service/approvals.rs` for what an invoice prints). Backups and export
copy the whole database, so they need no change unless a file outside the
database is added.

Then run the `splatno-verify` skill.
