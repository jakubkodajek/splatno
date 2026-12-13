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

## 2026-12-13 - obligations-watchdog
- Done: watchdog for income tax, social and health insurance ("Hlídač"):
  `obligation_settings` (migration 0005), yearly parameters for 2026 and
  2027 in `domain/obligations/params.rs`, estimate, deadline calendar with
  Czech public holidays, `splatno obligations`, obligation alerts in
  `run-due` and at desktop start-up, the Hlídač screen and the "Odvody a
  daně" section in Settings. Core and desktop each reviewed by a fresh
  reviewer; findings fixed.
- State: fmt, clippy, 225 workspace tests and the frontend checks green
  locally; branch `claude/project-thread-yf04sj`, stacked on
  `claude/overdue-reminders` (PR #11).
- Next: when ČSSZ publishes its 2027 pages (January 2027), re-check the
  2027 social figures marked as secondary or `[derived]` in `params.rs`.
- Blockers / open questions: the open tags PR (#13) also has a migration
  0005; whichever merges second must be renumbered to 0006 first. Not
  modelled: a year that is partly main and partly secondary activity,
  recorded payments, other income.
