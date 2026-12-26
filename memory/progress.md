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

## 2026-12-26 - client-invoicing-rules
- Done: per-customer invoicing rules on contacts (due days from delivery,
  send-by day for last month's invoice, mileage rate), invoice delivery
  date (`mark_delivered`, GUI + CLI), `Invoice::payment_due` used by every
  overdue check (SQL mirror `PAYMENT_DUE` in `db/overview.rs`), e-mail note
  (never printed, frozen at issue), travel-expense helper, ISDOC 6.0.2
  export (`output/isdoc.rs`, validated with xmllint against the official
  XSD), send deadlines on the dashboard, in `run-due` and the start-up
  notification. Migration 0005_client_invoicing_rules.sql.
- State: fmt, clippy and `cargo test --workspace --all-features --locked`
  green; branch `claude/project-thread-f4m6iz` (base
  `claude/overdue-reminders`).
- Next: merge order. Migration 0005 is also used by PR #13 (tags) and #17
  (obligations); whichever merges later renumbers (this one to 0006).
- Blockers / open questions: contractual late-payment interest in the
  reminder text was left out (ask Jakub).
