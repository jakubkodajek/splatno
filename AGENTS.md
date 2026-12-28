# AGENTS.md

Canonical instructions for every AI coding agent in this repository (Claude
Code, OpenAI Codex, GitHub Copilot, Cursor, Gemini, ...). `CLAUDE.md` imports
this file; `.github/copilot-instructions.md` points here. Every line is loaded
into every session, so keep it short and move procedures into skills.

## Project

Splatno is local-first invoicing for one Czech sole trader (OSVČ), the
repository owner (Jakub). A Rust core, a `splatno` CLI and a Tauri 2
desktop app share one SQLite file. Built for the owner's own use; the
source is public under the MIT licence. Keep personal and client details
out of the repository, its history and PR text.

The top priority is an invoice PDF with a QR Platba code that is legally
correct and never changes after it is issued.

Before non-trivial work read `memory/project-context.md` (scope, status,
glossary), the latest entries of `memory/progress.md`, and
`docs/architecture.md` (layers, invariants, where to change what).

## Status and scope

Milestone M1 (MVP) is in progress. Scope decided by Jakub on 2026-11-02,
updated 2026-12-26:

- **Deferred:** Moneta, statement-file import, payment orders. Do not build
  them, and do not add dependencies for them, until Jakub says so.
- **In:** profile, contacts (ARES), drafts, issuing with PDF/A and QR Platba
  (Typst), mark paid by hand, dashboard, backups, export, recurring
  templates (F16, pulled forward), desktop app, read-only Fio bank sync with
  payment matching (Jakub 2026-12-26, `docs/bank-sync.md`), in-app updates from
  this repository's signed GitHub releases (Jakub 2026-12-28, ADR-0004), and the local MCP server
  `splatno mcp` (stdio, `Actor::Mcp`; wanted by Jakub 2026-11-28,
  `docs/mcp.md`).
- **Not needed now:** expenses (F18), because flat-rate expenses need no
  expense records for the income-tax return.

Requirements have IDs F1..F25 in Jakub's specification (a document outside
the repository; ask him for it if a task needs a requirement's text). The
known status per ID is in `memory/features.json`. When a decision here and
the spec disagree, this file wins, because it holds the later decisions.

## Stack

- Rust workspace, edition 2024, MSRV in `Cargo.toml` (`rust-version`, 1.92
  because Typst 0.15 needs it; the CI `msrv` job checks it).
- `splatno-core`: domain, money, validation, numbering, SQLite through
  `rusqlite` (bundled), use cases, PDF (Typst as a library), QR Platba,
  backups, export. No UI, no async runtime.
- `splatno-mcp`: the hand-written MCP stdio server (ADR-0002) and
  `assistants`, which adds it to AI apps' settings files. Served by the
  desktop app (`<exe> mcp`, no window) and the CLI (`splatno mcp`). Tools
  call `service` with `Actor::Mcp` and never offer GUI-only actions.
- `splatno-keychain`: the bank token in the OS keychain (ADR-0003), for the
  CLI and the desktop app; never a dependency of `splatno-mcp`.
- `splatno-cli`: the `splatno` binary (`splatno --help`). Stdout carries
  only command output; diagnostics go to stderr, because `splatno mcp`
  owns stdout.
- `apps/splatno-desktop`: Tauri 2 + Svelte 5 + TypeScript. Its Rust
  commands call `splatno_core::service` with `Actor::Gui`; the frontend only
  draws and asks. `updates.rs` wraps the Tauri updater plugin, from Rust only
  and in release builds only. It is a workspace member, so building the workspace on
  Linux needs the WebKitGTK libraries (`TAURI_LINUX_DEPS` in CI) and a built
  frontend (`npm ci && npm run build` in `apps/splatno-desktop`).

## Commands

From the repository root. CI (`.github/workflows/ci.yml`) runs the same on
Linux, Windows and macOS. The `Makefile` wraps them for Linux and macOS
(and Git Bash on Windows); the cargo commands are the source of truth.

| Task | Command |
| --- | --- |
| Everything CI runs (Linux) | `make check` |
| Format / check | `cargo fmt --all` / `cargo fmt --all --check` |
| Lint | `cargo clippy --workspace --all-targets --all-features --locked -- -D warnings` |
| Test | `cargo test --workspace --all-features --locked` |
| Core + CLI only (no WebKitGTK) | `make test-core` |
| One test file | `cargo test -p splatno-core --test issuing` |
| Frontend checks | `make frontend` (svelte-check, contrast, build) |
| Dependency audit | `cargo deny check advisories bans licenses sources` |
| MSRV | `cargo +1.92 check --workspace --all-targets --locked` |
| Agent files in sync | `python3 scripts/sync_agents.py --check` |
| Desktop app on demo data | see `apps/splatno-desktop/README.md` |
| Demo invoice PDF | `cargo run -p splatno-core --example sample_invoice -- sample.pdf` |
| Release installers | push a `v*` tag; see `docs/releasing.md` |

`--locked` means `Cargo.lock` must already match; after adding a dependency
run a plain `cargo build` once and commit the lock file.

## Rules that must not be broken

- **Issued means frozen.** Only drafts change. Issuing allocates the number,
  snapshots supplier and customer, renders the PDF and freezes every printed
  field in one transaction. SQLite triggers enforce it too; never weaken a
  trigger to make a feature work. Corrections are credit notes.
- **Legal fields per VAT mode.** Issuing refuses an invoice that misses a
  field its VAT mode requires; a non-payer invoice can never hold VAT. Use
  the `splatno-legal-rules` skill before touching validation, numbering,
  dates, QR Platba or the PDF text.
- **Layers call downwards only:** front ends → `service` → `db` →
  `domain`/`money`. Front ends call `service` (and backup/export) only,
  never `db` and never SQL. Totals and rounding are computed only in core.
- **Every write is a service function:** one `BEGIN IMMEDIATE` transaction
  that validates, changes the data and writes the audit log.
- **Actors.** Issue, approve, reject, delete draft and mark paid are
  `Actor::Gui` only (`service::require_gui`); settings refuse `Actor::Mcp`.
  The check lives in core, not in a front end.
- **Errors are codes, not sentences.** Core returns `Error::code()` and
  `Issue`s; the GUI words them in Czech and English.
- **Schema changes are new migration files.** Never edit a migration that
  is on main (a hook blocks it).
- **Cross-platform.** Builds and tests pass on Linux, Windows and macOS.
  Use `std::path`, `directories` and `tempfile`; no hard-coded `/`, no
  shelling out, no Unix-only APIs without a Windows branch.
- **No real data in the repo.** Tests, fixtures and screenshots use the
  generated demo profile, never a real IČO, name or account number.
- **Secrets** (Fio token; later SMTP password) only in the OS keychain.
  `Actor::Mcp` never reaches bank data. The update signing key exists only in
  the GitHub environment `release`; never ask for it.
- **Network:** only ARES, the Fio API and this repository's GitHub releases.
- **Dependencies** pass `cargo deny` (licences in `deny.toml`). GitHub
  Actions are pinned to full commit SHAs with the tag in a comment; checkouts use
  `persist-credentials: false`; npm runs no install scripts (`.npmrc`).
  Release jobs that can write never build (`docs/releasing.md`).
- **Hand-editable code.** Plain SQL, small modules, doc comments that say
  why. Cite the law or doc behind every legal rule; mark conventions
  without a source as such.
- **Language.** Jakub writes in Czech. Code, comments, commits, docs and
  identifiers are in English; Czech legal terms may appear in parentheses.

## How agents work here

1. **Explore → plan → test → implement → verify → review.** For anything
   bigger than a small fix, plan in `.work/<task-slug>/plan.md` first
   (`.work/` is git-ignored scratch space). The full protocol, roles and
   report formats are in `docs/agent-workflow.md`.
2. **One feature at a time,** picked from `memory/features.json`.
3. **Evidence over assertion.** Done means the relevant commands above pass
   and their output is shown. UI work also needs a screenshot.
4. **Never weaken tests** (delete, skip, loosen an assertion, `#[ignore]`)
   without Jakub's decision recorded in the PR.
5. **Separation of duties.** The agent that wrote code does not approve it;
   a fresh reviewer context does.
6. **Update memory before you stop:** `memory/progress.md`, plus
   `memory/decisions.md` and `memory/lessons-learned.md` when they apply.

| Skill | Use it to |
| --- | --- |
| `feature` | build one feature with the full multi-agent pipeline |
| `review` | parallel review + independent verification of a branch or PR |
| `bug-hunt` | adversarially break a module and turn bugs into regression tests |
| `ux-audit` | check the desktop app's screens, states and accessibility |
| `handoff` | end a session: clean tree, memory updated |
| `adr` | record a significant technical decision in `docs/adr/` |
| `splatno-verify` | run the local checks before a commit or PR |
| `splatno-use-case` | add or change anything that writes data |
| `splatno-schema-change` | change the SQLite schema, migrations or triggers |
| `splatno-legal-rules` | change invoice fields, VAT modes, numbering, dates, QR Platba |
| `splatno-review` | the Splatno review checklist (architecture, security) |

Skills live in `.claude/skills/<name>/SKILL.md`; assistants that do not load
skills read them as plain checklists.

## Pull requests

- Commit or push only when asked, on a feature branch, with short
  imperative messages like the existing history (`Add ...`, `Address
  review: ...`); open a pull request against `main`. Never force-push
  `main`.
- Fill in `.github/pull_request_template.md` with the verification output.
- Review guidance for automated reviewers is in `REVIEW.md`.
