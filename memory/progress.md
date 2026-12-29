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

## 2026-11-28 - mcp-server
- Done: `splatno mcp`, a hand-written MCP stdio server in
  `crates/splatno-cli/src/mcp/` (ADR-0002) with 15 tools over `service`
  and `Actor::Mcp`: read overview/invoices/contacts, overdue and reminder
  text (from PR #11), ARES lookup, create/update contacts and drafts,
  duplicate, request_issue. No GUI-only action is exposed. Setup guide
  `docs/mcp.md`; scope docs no longer call MCP deferred.
- State: branch claude/project-thread-3nop96, stacked on
  claude/overdue-reminders (#11 -> #10 -> #9). Core + CLI tests, clippy
  and fmt pass locally; CI does not run (Actions billing).
- Next: Jakub tries it in Claude Desktop/Code on his database; then flip
  the `MCP` item in `features.json` (status is Jakub's to change).
- Blockers / open questions: MCP 2026-07-28 (stateless, `server/discover`)
  not implemented; add when clients require it.

## 2026-11-28 - mcp-connect-ai (follows mcp-server, same branch)
- Done: as in Jakub's Buzzdome and Tectora, the desktop app itself is the
  MCP server (`<exe> mcp`, no window). The server moved to its own crate
  `crates/splatno-mcp` (served by the desktop app and `splatno mcp`).
  `splatno_mcp::assistants` (ported from Tectora) adds the `splatno`
  entry to Claude Desktop, Codex (`toml_edit`) and Antigravity settings;
  **Nastavení → Připojit AI** shows each app's state with a Připojit
  button, plus a copyable `claude mcp add` command and JSON. New tool
  `splatno_guide` (16 tools).
- State: branch claude/project-thread-3nop96 (PR #12). Checks run
  locally; CI does not run (Actions billing).
- Next: Jakub connects Claude Desktop from the app on macOS and tries a
  request; then flip the `MCP` item in `features.json`.
- Blockers / open questions: MCP 2026-07-28 not implemented.

## 2026-12-26 - client-invoicing-rules
- Done: per-customer invoicing rules on contacts (due days from delivery,
  send-by day for last month's invoice, mileage rate), invoice delivery
  date (`mark_delivered`, GUI + CLI), `Invoice::payment_due` used by every
  overdue check (SQL mirror `PAYMENT_DUE` in `db/overview.rs`), e-mail note
  (never printed, frozen at issue), travel-expense helper, ISDOC 6.0.2
  export (`output/isdoc.rs`, validated with xmllint against the official
  XSD), send deadlines on the dashboard, in `run-due` and the start-up
  notification. Migration 0006_client_invoicing_rules.sql (renumbered from 0005 at merge).
- State: fmt, clippy and `cargo test --workspace --all-features --locked`
  green; branch `claude/project-thread-f4m6iz` (base
  `claude/overdue-reminders`).
- Next: merge order. Migration 0005 is also used by PR #13 (tags) and #17
  (obligations); whichever merges later renumbers (this one to 0006).
- Blockers / open questions: contractual late-payment interest in the
  reminder text was left out (ask Jakub).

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

## 2026-12-26 - invoice-designs
- Done: importable invoice designs per customer (JSON format
  `splatno-invoice-design` v1, `docs/invoice-designs.md`): 4 layouts, 3
  embedded fonts, colours with contrast checks, logo, tagline/footer.
  Migration 0008_invoice_designs (renumbered from 0005 at merge: 0005 is also used by
  PRs #13, #17 and the client-rules branch), design frozen on issue,
  approval fingerprint includes the design, CLI `design`, desktop Settings
  section and contact picker. Branch claude/project-thread-1d3uie on
  claude/overdue-reminders.
- State: fmt, clippy, all workspace tests, svelte-check green locally;
  cargo-deny advisories red as on the base branch (PR #19 fixes the stack).
- Next: merge-order renumbering of migration 0005.
- Blockers / open questions: none.

## 2026-12-26 - merge-all-open-prs
- Done: merged every open PR (#9-#23, Dependabot #14-#16 included) into
  main through one integration branch with merge commits. Migrations
  renumbered at merge: 0005 tags, 0006 client invoicing rules, 0007
  obligation settings, 0008 invoice designs. Fixes in the merged tree: MCP
  `list_invoices` sets `tag_id: None` (PR #12 predates the tag filter), a
  duplicate `Language` import in `api.ts`, setup-node v7.1.0 in
  `release.yml` as well.
- State: fmt, clippy, 351 tests, svelte-check, contrast, build, agent sync
  and hook tests pass locally on Linux; cargo-deny and MSRV left to CI.
- Next: MCP tag filter for `list_invoices`; first release v0.2.0.
- Blockers / open questions: none.

## 2026-12-26 - release-0.2.0
- Done: version 0.2.0 in Cargo.toml, package.json, tauri.conf.json and both
  lock files; removed three duplicate, identical @emnapi entries a merge
  left in package-lock.json.
- State: branch claude/release-0.2.0; CI on main cannot start until
  Actions billing is fixed.
- Next: once main's push CI run is green, tag v0.2.0 (docs/releasing.md).

## 2026-12-26 - fio-bank-sync
- Done: plan and API facts in `.work/fio-bank-sync/`, contract skeleton and
  `splatno-keychain` crate (e144e93), docs slice: `docs/bank-sync.md`,
  ADR-0003 (Proposed), scope text in the docs.
- State: branch claude/project-thread-5gtb3e; core, keychain/CLI and desktop
  slices in progress in parallel, so the docs describe the agreed design, not
  finished code. No request was made to the real bank and no real keychain
  was used.
- Next: finish the slices, then compare `docs/bank-sync.md` with the code.
- Blockers / open questions: the scope text in `AGENTS.md`,
  `memory/project-context.md` and `.claude/` still says deferred until the
  prepared patch is applied; the test with a real read-only token is Jakub's;
  his answers to the questions in section 14 of the plan.

## 2026-12-26 - fio-bank-sync (integration)
- Done: the slices work together (7551c46 plus uncommitted integration
  changes): demo database and recorded fixtures run on real core, the
  desktop window was opened on demo data, tests for the REPLACE triggers,
  `connections_at` and "every bank error code is worded", `test-core` covers
  `splatno-keychain`, docs compared with the code.
- State: branch claude/project-thread-5gtb3e; see the check output in
  `.work/fio-bank-sync/integration.md`.
- Next: independent review of the whole branch.
- Blockers / open questions: no real bank request and no real keychain yet;
  the test with a real read-only token is Jakub's.

## 2026-12-26 - fio-bank-sync (review fixes)
- Done: the confirmed review findings in core, CLI, desktop app and docs. New
  for the user: days nobody downloaded stay visible until cleared, the
  dashboard says when downloads fail or the bank reversed a payment, a
  confirmation of a different amount says that the whole invoice becomes paid,
  error texts have a next step, focus after refused actions, download button
  and "assign to another invoice" in Platby.
- State: branch claude/project-thread-5gtb3e, uncommitted on c8e007a; check
  output in `.work/fio-bank-sync/fix1-core.md` and `fix1-desktop.md`.
- Next: a fresh reviewer checks these fixes, then commit and PR.
- Blockers / open questions: no real bank request and no real keychain yet;
  with the first real token check A-8 in `docs/bank-sync.md` first (booking
  days). Jakub's decision on the corrected test expectations (listed in
  `decisions.md`) must be recorded in the PR.

## 2026-12-26 - fio-bank-sync (review round 2 fixes)
- Done: all minor findings of the second review. Failed downloads and failed
  access are stored apart (`download_error` in migration 0009, not on main), a
  cursor from a wrong clock is corrected when a request notices it, a token
  taken away during the keychain prompt is not sent, a failed replacement puts
  the old token back, reversals keep their pair, no `splatno bank` command
  repeats a pasted token, one due date per invoice on the dashboard, clearer
  Czech texts ("stáhnout" everywhere).
- State: branch claude/project-thread-5gtb3e, committed; a fresh verifier
  checked the round-2 fixes (ship, minor items only). fmt, clippy, 582
  workspace tests, frontend, cargo-deny and MSRV pass locally on Linux.
  Nothing has contacted the real Fio API or a real OS keychain yet.
- Next: Jakub tests with a real read-only token (start with assumption A-8
  in `docs/bank-sync.md`), then PR against main of the new public repository.
- Blockers / open questions: unchanged: no real bank request and no real
  keychain yet; what a wrong clock can still hide is listed in
  `docs/bank-sync.md`.

## 2026-12-27 - no-errors
- Done: a bug hunt over the whole app and the fixes (8897383), then their
  integration: `splatno-desktop run-due` and the CLI share one implementation,
  backup folder and "back up now" in Settings, a notice on the dashboard while
  backups are off or fail, restore over a damaged database, complete export,
  migration 0010, date bounds, unprintable characters refused, new Windows data
  folder, truthful message when a bank token may remain, no EUR in the draft
  editor, a clear refusal of totals QR Platba cannot carry.
- State: branch claude/project-thread-fc24au; reports with the check output in
  `.work/no-errors/fix-*/report.md`. Run on Linux only.
- Next: Jakub decides the open questions below, then PR and release.
- Blockers / open questions: a wider number pattern within a year, a way to
  change the default bank account, whether a new customer can be "late" for last
  month; text typed during a save in Odvody a daně is still lost, and closing the
  window with unsaved changes does not ask; nothing ran on Windows or macOS.

## 2026-12-27 - no-errors (review fixes)
- Done: the findings of three fresh reviewers. `UPDATE OR REPLACE` (and a
  taken hidden rowid) can no longer remove issued rows (triggers added to 0010,
  not on main yet); restore works whichever page is damaged and refuses to
  rename a database another program has open; `backup --verify` always goes on to
  the snapshot; stored designs with invisible characters work again; template
  notes are checked at save and one unreadable template does not stop `run-due`;
  long words no longer slow down issuing; numbered PDF copies in Downloads are
  never replaced; text typed while saving or issuing is not lost.
- State: branch claude/project-thread-fc24au, committed; check output in
  `.work/no-errors/fix-review/report.md`. Run on Linux only.
- Next: merge the financial fixes and the restyled screens, run every check
  on the combination, then the first release from main.
- Blockers / open questions: as above; a development database already at
  version 10 lacks the new triggers and must be created again.

## 2026-12-27 - fin-audit (financial correctness audit and fixes)
- Done: audit of invoice money, VAT limits, dates, QR Platba, ISDOC, payment
  matching, yearly totals and the obligations watchdog against primary
  sources (ČSSZ, VZP, Finanční správa, ČBA). Fixed: 2026 yearly social
  minimum (205 668), 2027 decisive amount (123 991), social rounding order,
  basic and electronic overview deadlines, 2026 flat tax amounts, misleading
  set-aside share, future paid dates, cleared draft fields, a contact's due
  days, month window, negative totals, IBAN of another account (save and
  issue), ISDOC IBAN, QR mention in e-mails, account digits, SPAYD letters.
- State: branch claude/project-thread-rbhbyl on top of ui-polish 5de86c7;
  fmt, clippy, workspace tests, frontend and MSRV pass locally on Linux;
  cargo-deny not run (no dependency changed). A fresh reviewer read the
  diff; its blocker and should-fix findings are fixed.
- Next: Jakub decides the open items: received-amount model (part payments,
  reversals, paid-date correction), tax regime per year, exemption from
  social advances for new OSVČ, tax advances per year, supply date of
  recurring January invoices, VAT mode by supply date, "daň odvede
  zákazník". Re-check health-insurer overview dates for 2027 once published.
- Blockers / open questions: nine old test expectations were corrected to
  the published figures (listed in the PR); AGENTS rule 4 wants Jakub's
  decision recorded there.

## 2026-12-28 - no-errors (release candidate)
- Done: merged the financial audit fixes and the restyled screens into this
  branch and ran a final pass on the combination in the real window. Fixed
  what it found: section links scrolled the whole window, refused actions
  showed their error outside the visible area, tag characters passed as a
  visible name.
- State: branch claude/project-thread-fc24au, PR 9 against main; every check
  passes locally on Linux and in CI on Linux, Windows and macOS.
- Next: Jakub merges PR 9, then the first release from main.
- Blockers / open questions: installers, a real keychain and the real Fio API
  are still untested; the open decisions are listed in the PR.

## 2026-12-28 - received-income
- Done: income (dashboard, flat-tax tracker, obligations) counts money
  received on its day instead of invoice totals; part payments set
  `partially_paid`; reversed payments drop out and are owed again; matching,
  unpaid and overdue sums, alerts and the reminder use the outstanding
  amount; `received` in `invoices.csv`; desktop shows the rest and a warning
  for a reversed payment. Rules and limits: `docs/bank-sync.md`, "How income
  is counted".
- State: implemented on a worktree branch from main 2231ccd, checked locally on
  Linux; review findings fixed (confirming pins the amount and status shown,
  the paid day is the latest booking day, MCP shows `outstanding` everywhere).
- Next: a PR; it must list the changed
  expectations in `tests/bank_payments.rs` for Jakub (AGENTS.md rule 4).
- Blockers / open questions: money that replaces a reversed payment outside
  the connected bank account cannot be recorded.

## 2026-12-28 - app-updates
- Done: in-app updates (ADR-0004). Core: migration 0011_update_settings,
  `service::settings::save_update_settings`. Desktop: `updates.rs`, the gate
  in `state.rs`, five commands, Nastavení > Aktualizace, the notice in the
  sidebar. Release workflow: jobs `sign` (environment `release`) and a
  verifying `publish`, nine files, tested by `scripts/test_release.py`.
- State: branch claude/project-thread-r2rj1i. The macOS and
  Windows installs, the job `build` and a real update have not run.
- Next: Jakub does the one-time setup in `docs/releasing.md` (key,
  environment `release`, tag ruleset) before the tag v0.2.0; then a small
  0.2.1 to try a real update on the Mac first.
- Review round 1 fixed: the window is covered during an install, a blocked
  installer on Windows no longer hides it, checking again works with a version
  on offer, a closed database offers the install without a backup at once, a
  retry keeps the download, `publish` refuses a published release or a moved
  tag. The docs say which tokens the signing does not stop.
- Review round 2 fixed: a late status answer no longer takes the cover off
  during an install (`npm run check:updates` guards it), a download ends after
  30 minutes, a failed install shows the window again; the setup in
  `docs/releasing.md` has a new order of steps, tests the clipboard properly,
  and says what a `gh` login left on the Mac allows.
- Blockers / open questions: the release workflow refuses a tag until the
  public key is in `tauri.release.conf.json`. `features.json` has no item for
  updates; Jakub adds items. Whether macOS asks for the keychain again after an
  update is not known.
