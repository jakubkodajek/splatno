# Splatno

Local-first invoicing for one Czech sole trader (OSVČ): Rust core, a CLI, a
Tauri 2 desktop app and a local MCP server for AI apps (see `docs/mcp.md`),
all sharing one SQLite file.
Builds and runs on Linux, Windows and macOS.

## Layout

```
crates/splatno-core/      domain model, validation, numbering, money, SQLite storage
  src/money.rs            amounts in minor units; every rounding rule
  src/domain/             plain types and rules, no I/O
  src/db/                 one module per table group, plain SQL
  src/db/migrations/      schema as .sql files (applied in order)
  src/output/             QR Platba (SPAYD), QR SVG, PDF rendering, e-mail text
  src/output/pdf/invoice.typ   the invoice template (Typst)
  src/service/            use cases: one transaction + audit entry each
  src/backup/             snapshots, retention, verify, restore
  src/export/             full export to JSON, CSV and document files
  assets/fonts/           Inter, Source Serif 4, IBM Plex Mono (SIL OFL 1.1), embedded in the PDF
  examples/               sample_invoice: writes a demo PDF
  tests/                  integration tests against real SQLite
crates/splatno-keychain/  the bank token in the OS keychain
crates/splatno-cli/       the `splatno` binary
apps/splatno-desktop/     Tauri 2 + Svelte 5 desktop app
docs/                     architecture, agent workflow, ADRs, backups and scheduling guides
memory/                   project memory for humans and AI agents
```

Layers only call downwards: `service` → `db` → `domain`/`money`. Front ends
call `service` only (writes and reads), never `db`.

## Build and test

Requires Rust 1.92 or newer (Typst 0.15 needs it). SQLite is compiled in (`rusqlite` with the
`bundled` feature), so core, the CLI and the MCP server need nothing else:

```sh
cargo build -p splatno-cli
make test-core               # or: cargo test -p splatno-core -p splatno-mcp -p splatno-cli
cargo fmt --all
```

A plain `cargo build`, `cargo test` or `cargo clippy` also builds the desktop
app, which needs Node.js, a built frontend and on Linux the WebKitGTK
libraries: see [its README](apps/splatno-desktop/README.md).

```sh
cargo run -p splatno-cli -- init            # create the database in the data dir
cargo run -p splatno-cli -- info            # where it is, and its schema version
cargo run -p splatno-cli -- --db ./x.db init             # the same with another file
cargo run -p splatno-cli -- export-pdf 20260001          # issued PDF to a file
cargo run -p splatno-cli -- email-text 20260001          # text for the e-mail
```

## AI clients (MCP)

Splatno is a local MCP server for Claude Desktop, Claude Code, Codex,
Antigravity or another MCP client, over stdio (no port, no cloud). The AI can
read, prepare drafts, list overdue invoices, draft reminders and *request*
issuing; issuing, approving, marking paid and deleting stay in the desktop
app. Connect an app in **Nastavení → Připojit AI** (one click for Claude
Desktop, Codex and Antigravity; a copyable `claude mcp add` command for Claude
Code), or start `splatno mcp` from the CLI. Details:
[docs/mcp.md](docs/mcp.md).

## Invoice PDF

Issuing renders the invoice with [Typst](https://typst.app) 0.15, embedded as
a library: no external binary, no network. The template is
`crates/splatno-core/src/output/pdf/invoice.typ`; all data reaches it as JSON
already formatted for the invoice language (`src/output/pdf/view.rs` lists
the fields), so editing the layout never touches Rust. Check a change with:

```sh
cargo run -p splatno-core --example sample_invoice -- sample.pdf      # Czech
cargo run -p splatno-core --example sample_invoice -- sample-en.pdf en
```

The output is PDF/A-3b, stored in the database with its SHA-256 and checked
again on every read. Rendering is deterministic, so a stored PDF can be
reproduced from the invoice data. CZK invoices carry a QR Platba code.

## Recurring invoices and scheduled work

A recurring template holds a contact, lines and a monthly schedule (day of
month, every 1–12 months). On its date it creates a **draft**, never an issued
invoice; you check and issue the draft yourself. The note and line
descriptions may contain `{MM}`, `{YYYY}`, `{PREV_MM}` and `{PREV_YYYY}`, so
"Vývoj software {PREV_MM}/{PREV_YYYY}" run on 1 December reads
"Vývoj software 11/2026".

```sh
# make an invoice recurring on the 1st of every month
splatno recurring from-invoice 20260001 --name "Monthly development" --day 1
splatno recurring list
splatno run-due        # creates whatever is due; safe to run any number of times
```

`run-due` is meant for the OS scheduler, for example once a day (systemd,
cron, launchd or Task Scheduler: [docs/scheduling.md](docs/scheduling.md)). The
installers contain only the desktop app; there the same command is
`splatno-desktop run-due`, which opens no window. The app also does this work
each time it starts.

Installers are on the repository's Releases page. An installed app looks there
for a new version when it starts (Nastavení > Aktualizace turns that off) and
installs it on macOS and Windows when you press the button
([docs/releasing.md](docs/releasing.md)).

A computer that was off catches up on the next run (at most 12 drafts per
template per run). An occurrence never gets a second draft, even if you
deleted the first one.

## Bank sync (Fio, in progress)

With a read-only Fio token Splatno downloads the movements of your account
and suggests which invoice each payment belongs to; you confirm it in the
desktop app (**Platby**). The CLI can connect and download too (`splatno bank
--help`), but not confirm. The token stays in the operating system's keychain.
Setup, limits and error codes: [docs/bank-sync.md](docs/bank-sync.md). Moneta
and statement files are not supported yet.

## Backups

In the desktop app, choose the folder in **Nastavení → Zálohy**; until then
nothing is backed up. With the CLI:

```sh
splatno backup --set-dir /media/backup-disk/splatno   # once
splatno run-due                                       # daily, from a scheduler
splatno backup --verify
splatno backup --restore 2026-11-02T215900Z
splatno export --to ~/Desktop
```

See [docs/backups.md](docs/backups.md) for what is stored, retention and
restore, and [docs/scheduling.md](docs/scheduling.md) for cron, systemd,
launchd and Task Scheduler.

## Integrity rules

- Only drafts can change. Issuing allocates the number, snapshots supplier and
  customer, and freezes every printed field in one transaction.
- SQLite triggers refuse changes to issued invoices and their lines, deletion
  of issued invoices, any change to a stored PDF, and any change to the audit
  log, even from an outside SQLite tool.
- Issuing, approving AI requests, deleting drafts and marking paid are allowed
  only for the desktop app (`Actor::Gui`). AI clients create drafts and
  pending requests.

## Working with AI agents

The repository is set up for Claude Code, OpenAI Codex and GitHub Copilot:
rules in [AGENTS.md](AGENTS.md), project memory in [memory/](memory/), and a
plan → test → implement → review → verify workflow with specialised
subagents described in [docs/agent-workflow.md](docs/agent-workflow.md).

## License

[MIT](LICENSE). Fonts, icons and other third-party material keep their own
licences, listed in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

## Contributing and security

Splatno is a personal tool published as open source. See
[CONTRIBUTING.md](CONTRIBUTING.md) before opening a pull request and
[SECURITY.md](SECURITY.md) to report a vulnerability.
