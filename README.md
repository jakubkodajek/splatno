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
  src/backup/             snapshots, retention, verify, restore
  src/export/             full export to JSON, CSV and document files
  tests/                  integration tests against real SQLite
crates/splatno-cli/       the `splatno` binary
apps/splatno-desktop/     Tauri app (placeholder)
docs/                     backups and scheduling guides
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

## Backups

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
  of issued invoices, and any change to the audit log, even from an outside
  SQLite tool.
- Issuing, approving AI requests, deleting drafts and marking paid are allowed
  only for the desktop app (`Actor::Gui`). AI clients create drafts and
  pending requests.

## License

MIT
