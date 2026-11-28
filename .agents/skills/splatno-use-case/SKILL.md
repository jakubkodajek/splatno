---
name: splatno-use-case
description: Adds or changes a Splatno use case (anything that writes data) end to end through domain, db and service, with the actor rule, one transaction, the audit entry, error codes and tests. Use when a front end (desktop app, CLI, later MCP) needs to change data.
---

# Add or change a use case

Front ends never write SQL and never decide business rules. Every change
to the data is one public function in `crates/splatno-core/src/service/`.
Each step below is needed.

1. **Domain first.** Put new types and rules in `src/domain/` as plain
   structs and functions with no I/O and no clock (take `today:
   NaiveDate` as an argument). Enums stored as text use `text_enum!`
   (`src/macros.rs`). Validation returns `Vec<Issue>` with an
   `IssueCode` and a dotted field path; free text goes through
   `domain/text.rs` limits. Money is `Amount`; multiply only through
   `Decimal` and round in `money.rs`.
2. **Storage.** SQL goes in the `src/db/` module of its table group, as
   plain SQL strings with `params!` and a `from_row`. Functions take
   `&Connection`. A new column or table is a migration: see the
   `splatno-schema-change` skill.
3. **Service function.** Signature `fn name(db: &mut Database, actor:
   Actor, ...) -> Result<T>`. In this order:
   - the actor rule first: `require_gui(actor, "name")` for issue,
     approve, reject, delete draft, mark paid and anything else
     irreversible; `require_not_mcp` for settings and profile. Update the
     table at the top of `service/mod.rs`.
   - normalise and validate the input before opening the transaction
     (`check(...)?`).
   - `db.write(|tx| { ... })` for the whole change. It is `BEGIN
     IMMEDIATE`; do not open another transaction inside, and do not do
     slow work (network, ARES) inside it. Rendering the PDF during
     issuing is the one deliberate exception, so a failed render rolls the
     number back.
   - re-read the state you depend on inside the transaction (another
     process may have changed it); refuse a non-draft invoice with
     `Error::InvoiceLocked`.
   - `db::audit::record(tx, actor, entity, id, action, &diff)` in the same
     transaction, for every write.
4. **Errors.** Return `Error` variants with stable codes (`error.rs`).
   Never put a user-facing sentence in core; a new code needs Czech and
   English wording in the desktop app's message catalog. A new
   `Error::Conflict` code is a `&'static str` in snake_case.
5. **Reads** that front ends need are small service functions over `db`;
   front ends never call `db` directly. Reads need no audit entry.
6. **Tests.** Unit tests for the domain rule next to the code. An
   integration test in `crates/splatno-core/tests/` against a real file
   (`common/mod.rs` has the demo profile and contact): the happy path, the
   refused actor (`Actor::Mcp` and `Actor::Cli` where GUI-only), a locked
   invoice, and that the audit entry exists. Use the demo data only.
7. **Docs.** Doc comment on the service function: what it does, who may
   call it, and the spec ID (F-number). Update `docs/architecture.md`
   if you added a module or a rule (rules for every session go in
   `AGENTS.md`, on Jakub's decision).

Things that must stay true afterwards: an issued invoice still cannot
change, totals are still computed only from lines, and a request approved
in the GUI still refuses a draft that changed since the request
(`service/approvals.rs` fingerprint). If the new use case can change what
an invoice prints (customer, bank account, VAT mode, lines), check that the
fingerprint covers it.

Then run the `splatno-verify` skill.
