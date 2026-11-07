---
paths:
  - "crates/splatno-core/src/db/migrations/**"
  - "crates/splatno-core/src/db/migrations.rs"
---

# Migration rules

Follow the `splatno-schema-change` skill. In short: add a new numbered file
and append it to `MIGRATIONS`, never edit one that is on `main` (the
`protect-files.sh` hook refuses it); recreate triggers after a table
rebuild; every new printed column joins `invoices_freeze_issued`; add a
`tests/schema.rs` case proving the database refuses the forbidden change.
