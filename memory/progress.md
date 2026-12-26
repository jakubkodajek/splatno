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

## 2026-12-26 - invoice-designs
- Done: importable invoice designs per customer (JSON format
  `splatno-invoice-design` v1, `docs/invoice-designs.md`): 4 layouts, 3
  embedded fonts, colours with contrast checks, logo, tagline/footer.
  Migration 0005_invoice_designs (renumber at merge: 0005 is also used by
  PRs #13, #17 and the client-rules branch), design frozen on issue,
  approval fingerprint includes the design, CLI `design`, desktop Settings
  section and contact picker. Branch claude/project-thread-1d3uie on
  claude/overdue-reminders.
- State: fmt, clippy, all workspace tests, svelte-check green locally;
  cargo-deny advisories red as on the base branch (PR #19 fixes the stack).
- Next: merge-order renumbering of migration 0005.
- Blockers / open questions: none.
