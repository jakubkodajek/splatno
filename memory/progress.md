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

## 2026-11-28 - invoice-tags
- Done: user-defined invoice tags (migration 0005_tags.sql, `domain::tag`,
  `db::tags`, `service::tags`, tag filter in `InvoiceFilter`, tags in
  `InvoiceSummary`/`InvoiceDetail`, duplicate copies tags); desktop: tag
  manager in Settings, tag picker in the invoice view, chips and a tag
  filter in the invoice list, tag palette tokens checked for contrast.
- State: fmt, clippy, workspace tests, svelte-check and contrast green
  locally; branch claude/project-thread-zdx18d, based on claude/redesign-ui.
- Next: recurring templates could carry tags for the drafts they create;
  the CLI (`splatno invoices --tag`) and MCP could list tags.
- Blockers / open questions: none.

## 2026-12-26 - secure-releases
- Done: tag-triggered `release.yml` modelled on Buzzdome (build jobs with a
  read-only token and no cache; prepare/publish jobs build nothing and use
  no action; draft release + SHA256SUMS), `tauri.release.conf.json`,
  `.npmrc` (ignore-scripts, min-release-age), Dependabot for cargo and npm
  with a 7-day cooldown, `persist-credentials: false` in CI,
  `docs/releasing.md`.
- State: branch claude/project-thread-0q8a5z; Linux `.deb` bundle built
  locally; the workflow itself has not run yet (needs a tag).
- Next: first release v0.1.0 once main's CI is green.
- Blockers / open questions: private repo on Free/Pro has no required
  reviewers or attestations, so the draft release is the approval step.

## 2026-12-26 - ci-speed
- Done: `ci.yml` cancels superseded PR runs (never runs on main), a
  `changes` job skips the Rust and frontend jobs on PRs that touch only
  docs, memory or agent config, rust-cache saves only on main, weekly
  scheduled + manual run on main, `timeout-minutes` on every job.
- Baseline (PR #19 run, all cold, no cache hit): Windows 57 min (clippy 17,
  test 36 compile, tests run in ~10 s), Ubuntu 36, macOS 7, MSRV 9.
- State: branch claude/project-thread-t5prcy, based on the secure-releases
  branch (claude/project-thread-0q8a5z); merge that PR first.
- Next: measure a warm run after the first push to main. Possible follow-up:
  one integration-test binary per crate (fewer Typst links on Windows), not
  done now because the open stacked PRs add test files.
