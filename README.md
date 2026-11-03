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
  src/output/             QR Platba (SPAYD), QR SVG, PDF rendering, e-mail text
  src/output/pdf/invoice.typ   the invoice template (Typst)
  src/service/            use cases: one transaction + audit entry each
  assets/fonts/           Inter (SIL OFL 1.1), embedded in the PDF
  examples/               sample_invoice: writes a demo PDF
  tests/                  integration tests against real SQLite
crates/splatno-cli/       the `splatno` binary
apps/splatno-desktop/     Tauri app (placeholder)
```

Layers only call downwards: `service` → `db` → `domain`/`money`. Front ends
call `service` (to change data) and `db` (to read).

## Build and test

Requires Rust 1.92 or newer (Typst 0.15 needs it). SQLite is compiled in (`rusqlite` with the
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
cargo run -p splatno-cli -- export-pdf 20260001          # issued PDF to a file
cargo run -p splatno-cli -- email-text 20260001          # text for the e-mail
```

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

## Integrity rules

- Only drafts can change. Issuing allocates the number, snapshots supplier and
  customer, and freezes every printed field in one transaction.
- SQLite triggers refuse changes to issued invoices and their lines, deletion
  of issued invoices, any change to a stored PDF, and any change to the audit
  log, even from an outside SQLite tool.
- Issuing, approving AI requests, deleting drafts and marking paid are allowed
  only for the desktop app (`Actor::Gui`). AI clients create drafts and
  pending requests.

## License

MIT
