# REVIEW.md

Guidance for automated and human reviewers of Splatno. Read by the `/review`
skill, the reviewer subagents and the optional Claude review workflow. The
full checklist is `.claude/skills/splatno-review/SKILL.md`; the invariants
are in `docs/architecture.md`.

## What to flag (in priority order)

1. **Integrity of issued data:** any path that can change an issued invoice,
   its lines, its stored PDF or the audit log; a gap or duplicate in the
   number series; a printed field missing from the approval fingerprint or
   from `invoices_freeze_issued`.
2. **Legal correctness:** a field its VAT mode requires is missing, VAT on a
   non-payer invoice, wrong dates or numbering, a legal rule without a
   source (see `splatno-legal-rules`).
3. **Correctness:** money arithmetic outside `money.rs` or with floats,
   off-by-one in dates and schedules, unhandled errors, `unwrap`/`expect` in
   non-test code, a write that is not one transaction with one audit entry.
4. **Security:** actor checks missing or in a front end, untrusted text
   reaching Typst source or SPAYD unescaped, path traversal, wider Tauri
   capabilities or CSP, secrets or personal data in code, logs or fixtures,
   the bank token anywhere but the OS keychain, bank data reachable over MCP.
5. **Data safety:** an edited shipped migration, a table rebuild that drops
   triggers, a restore that can overwrite good data.
6. **Tests:** changed behaviour without a test that fails on the old code;
   weakened, skipped or deleted tests; refused paths (wrong actor, locked
   invoice) untested.
7. **Contracts:** error codes, CLI flags or output, schema or Tauri command
   changes without docs and i18n updates.
8. **Cross-platform:** hard-coded `/`, `/tmp`, Unix-only APIs without a
   Windows branch, shelling out.

## What NOT to flag

- Formatting and anything clippy with `-D warnings` already enforces.
- Personal style preferences.
- Speculative issues without a concrete failing input.
- Deferred scope (Moneta, statement-file import, payment orders) being absent.
  Read-only Fio sync is in scope since 2026-12-26 (`docs/bank-sync.md`).
- The accepted risk that an AI client with shell access could edit the
  SQLite file directly (triggers are the last line), unless the diff makes
  it worse.

## Severity

- **critical:** issued data can change, a legally wrong invoice can be
  issued, data loss, a security hole. Blocks merge.
- **major:** wrong behaviour on a realistic input. Fix before merge.
- **minor:** edge case or maintainability issue. Can be a follow-up.
- **nit:** optional. Report at most three.

Every finding includes `file:line`, a concrete failure scenario (input →
wrong output) and a suggested fix.
