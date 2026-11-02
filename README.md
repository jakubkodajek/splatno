# Splatno

Local-first invoicing for one Czech sole trader (OSVČ): Rust core, a CLI with
an MCP server, and a Tauri 2 desktop app, all sharing one SQLite file.
Builds and runs on Linux, Windows and macOS.

## Layout

```
crates/splatno-core/      domain model, validation, numbering, money, SQLite storage
  src/money.rs            amounts in minor units; every rounding rule
  src/domain/             plain types and rules, no I/O
  src/db/                 one module per table group, plain SQL
  src/db/migrations/      schema as .sql files (applied in order)
  src/service/            use cases: one transaction + audit entry each
  tests/                  integration tests against real SQLite
crates/splatno-cli/       the `splatno` binary
apps/splatno-desktop/     Tauri app (placeholder)
```

Layers only call downwards: `service` → `db` → `domain`/`money`. Front ends
call `service` (to change data) and `db` (to read).

## Build and test

Requires Rust 1.89 or newer. SQLite is compiled in (`rusqlite` with the
`bundled` feature), so there is nothing else to install.

```sh
cargo build
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --all
```

```sh
cargo run -p splatno-cli -- init            # create the database in the data dir
cargo run -p splatno-cli -- --db ./x.db info
```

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

`run-due` is meant for the OS scheduler, for example once a day:

- Linux (cron): `15 8 * * * /path/to/splatno run-due`
- macOS: a launchd agent with `ProgramArguments` = `splatno`, `run-due` and a
  `StartCalendarInterval`
- Windows: `schtasks /Create /SC DAILY /ST 08:15 /TN Splatno /TR "C:\path\to\splatno.exe run-due"`

A computer that was off catches up on the next run (at most 12 drafts per
template per run). An occurrence never gets a second draft, even if you
deleted the first one.

## Integrity rules

- Only drafts can change. Issuing allocates the number, snapshots supplier and
  customer, and freezes every printed field in one transaction.
- SQLite triggers refuse changes to issued invoices and their lines, deletion
  of issued invoices, and any change to the audit log, even from an outside
  SQLite tool.
- Issuing, approving AI requests, deleting drafts and marking paid are allowed
  only for the desktop app (`Actor::Gui`). AI clients create drafts and
  pending requests.

## License

MIT
