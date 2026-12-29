# Decision log

One line per decision, newest last. Significant or hard-to-reverse
decisions get an ADR in `docs/adr/`. Decisions before 2026-11-07 were
reconstructed from `CLAUDE.md`, code comments and the git history.
Format: `- YYYY-MM-DD: <decision> - <reason> [ADR-NNNN]`

- 2026-11-02: Rust workspace (core, CLI, Tauri 2 desktop) over one SQLite file in WAL mode - one user, local-first, several processes share the data
- 2026-11-02: Money as `i64` minor units, `Decimal` only for multiplication, one rounding rule in `money.rs` - exact sums, no float errors
- 2026-11-02: Issued invoices are frozen by SQLite triggers as well as by core - integrity even against outside SQLite tools; corrections are credit notes
- 2026-11-02: Every write is one service function with one `BEGIN IMMEDIATE` transaction and one audit entry - front ends cannot skip validation or audit
- 2026-11-02: Actor rules (`require_gui`, `require_not_mcp`) live in core - AI clients create drafts and requests, only the GUI issues, approves and marks paid
- 2026-11-02: Approvals pin the draft revision and a fingerprint of the printed content - approve refuses a request whose invoice changed (TOCTOU)
- 2026-11-02: Errors are stable codes and `Issue`s; the GUI words them - core stays language-neutral
- 2026-11-02: Scope: defer bank sync and MCP tools, pull recurring templates (F16) forward, skip expenses (F18) - Jakub's decision for M1
- 2026-11-02: Front ends call `service` only, also for reads, never `db` - one API for every front end
- 2026-11-02: Migrations have explicit version numbers in `PRAGMA user_version`; shipped files never change; newer files are refused (`SchemaTooNew`)
- 2026-11-02: Invoice PDF via Typst 0.15 as a library, one template, bundled Inter fonts, PDF/A-3b, data only through `sys.inputs` JSON - deterministic, no external binary, no template injection; MSRV raised to 1.92 for it
- 2026-11-02: PDF bytes stored in the database with SHA-256, checked on every read - the issued document itself is part of the frozen record
- 2026-11-02: Recurring templates create drafts, never issued invoices; `run-due` is idempotent and run by the OS scheduler - a human always checks before issuing
- 2026-11-02: ARES HTTPS client sits behind the `ares-client` feature of `splatno-core`; the IČO is checksum-checked before any request - core has no network code unless a front end opts in
- 2026-11-02: Issuing a CZK invoice fails and rolls back when QR Platba cannot be built - never issue a CZK invoice silently without a code
- 2026-11-02: Desktop frontend is Svelte 5 + TypeScript with no business logic, strict CSP, minimal Tauri capabilities
- 2026-11-02: GitHub Actions pinned to commit SHAs; dependencies checked by `cargo deny` - supply-chain hardening
- 2026-11-03: CI builds tests with `line-tables-only` debug info - full debug info for Typst and Tauri filled the Linux runner's disk
- 2026-12-26: CI cancels superseded PR runs, skips Rust jobs on docs-only PRs, saves Rust caches only from main (plus a weekly main run) - the private repo pays per minute and a cold run cost ~57 min on Windows; per-branch caches (~1 GB each) would overflow the 10 GB quota
- 2026-11-07: `AGENTS.md` is the canonical agent instruction file, imported by `CLAUDE.md`; agent and skill sources in `.claude/`, Codex/Copilot copies generated - one set of rules for every tool [ADR-0001]
- 2026-11-07: Multi-agent workflow (plan → tests → implement → parallel review → verifier) from the owner's project template, tailored to Splatno - separation of duties, evidence over claims
- 2026-11-28: Invoice tags (name, icon, colour) live in `tags` + `invoice_tags` outside the immutability triggers - never printed, so issued invoices can be (re)tagged; tagging does not bump `revision` or touch the approval fingerprint; managing tags is a setting (no MCP), tagging is open to all actors
- 2026-12-26: Scope: read-only Fio bank sync with payment matching is in for M1; Moneta, statement-file import and payment orders stay deferred - Jakub's decision (relayed by the coordinator session); replaces the bank-sync part of the 2026-11-02 scope entry
- 2026-12-26: Proposed: Fio token only in the OS keychain (`keyring-core`, crate `splatno-keychain`), only the `periods` endpoint with our own cursor, matches are suggestions that only the GUI confirms - the database is copied into backups and exports, and `paid` cannot be undone [ADR-0003]
- 2026-12-26: Bank matches are suggestions confirmed by a click in the GUI: one click for `exact` and `already_paid`, a second step for the rest; a confirmation pins the kind and the reasons the user saw - `paid` cannot be undone
- 2026-12-26: The first bank download covers today and the 88 days before it, not 89 - Fio does not say whether its 90-day limit counts days or hours, and 88 passes both ways, also across the autumn clock change
- 2026-12-26: Days that can no longer be downloaded are stored with the connection until the user clears them (`clear_gap`) - the start-up sync has no screen, so a gap in its report alone was lost
- 2026-12-26: A stored movement the bank reports on another day is kept and reported; with another amount or currency the whole answer is refused (`bank_movement_changed`) - one corrected day must not stop all syncs, but wrong money must
- 2026-12-26: `run-due` asks the bank last, after the backup - a keychain prompt can wait without a limit
- 2026-12-26: Closing the notice about a reversed payment reuses `dismissed_at`; the link, the invoice and the mark in its detail stay - no new column for "seen"
- 2026-12-26: Test expectations corrected in the bank-sync branch after its review, because they asserted the reviewed faults (the orchestrator's decision; AGENTS.md rule 4 wants Jakub's, so the PR must list them for him): `bank_sync.rs` `first_sync_asks_for_the_last_90_days`, `long_pauses_are_limited_to_89_days_and_report_the_gap`, `today_is_the_prague_day`, `verify_asks_for_today_and_stores_no_movement`, `every_request_is_audited_with_counts_and_codes_only`, `a_changed_text_is_ignored_but_changed_money_is_refused`, `a_missing_token_is_reported_and_no_longer_shown_as_saved`; `download.rs` `the_window_never_starts_after_today`; `fio.rs` `bank_text_is_cut_to_its_limit_in_characters`; `bank_payments.rs` `assignable_invoices_are_the_open_and_paid_ones_best_first`; `schema.rs` `bank_rows_are_checked`; CLI `sync_prints_counts_but_no_bank_data`; desktop `every_bank_error_code_is_worded` (14 codes)
- 2026-12-27: Windows data folder is `%LOCALAPPDATA%\cz.splatno.Splatno\data`, an existing database in the old folder stays in use - the old one is inside the install folder, so whoever deletes what an uninstall left behind would delete the invoices; not roaming, because a roaming profile copies the live database to a server and WAL needs a local disk
- 2026-12-27: Disconnecting a bank account works without a password store and reports `token_may_remain` in the result, the audit entry and the message; a locked store still refuses - otherwise a backup restored on a computer without a store could never be disconnected
- 2026-12-27: Issue and supply dates must be in the years 2000 to 2100 - a technical convention against typing errors, no legal source
- 2026-12-27: Characters no embedded invoice font can print, and invisible ones, are refused when text is saved (`unsupported_character`), and again at request, preview and issue for older data - before, the invoice failed only while rendering
- 2026-12-27: Migration 0010 refuses `INSERT OR REPLACE` over issued invoices, their lines, documents and the audit log - REPLACE deletes a row without firing the delete triggers; existing files need no cleaning, because UNIQUE never allowed such duplicates
- 2026-12-27: `run-due` is one function in core (`service/scheduled.rs`) for the CLI and the desktop program, and the English wording of error codes for terminals and logs is in core (`output/terminal.rs`) - two copies had begun to print different messages; the window's Czech wording stays in the frontend
- 2026-12-27: A CZK total too large for QR Platba is still refused at issue, now with the issue `qr_amount_too_large` on `total`; the error code stays `render_failed` - `tests/documents.rs` pins the code
- 2026-12-27: Minimum macOS is 13.0 - the frontend is built for Safari 16, which macOS 11 and 12 got only as an update (Apple's Safari 16 and 16.1 release notes)
- 2026-12-28: Income is the money received on the day it arrived, not the total of paid invoices: a part payment counts only what came and leaves the invoice partially paid, a reversed payment drops out, the part marked by hand is the total less every linked payment - derived on read (`domain/received.rs`), no migration and no status rollback, because the trigger lets the status move only forward and links are immutable
- 2026-12-28: A bank payment in another currency than the invoice is refused (`bank_movement_other_currency`) - it cannot be added to what was received
- 2026-12-28: In-app updates with the official Tauri updater plugin from signed GitHub releases, called from Rust only, never without a button press; Linux gets a link - Jakub asked for installers with updates; the signing key is readable by one job after his approval [ADR-0004]
- 2026-12-28: The app and `latest.json` use the lower-case address `github.com/jakubkodajek/splatno` as a constant, and the app compares it without regard to case - GitHub ignores the case, and `github.repository` may spell it `Splatno`
