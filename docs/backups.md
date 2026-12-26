# Backups, restore and export

Splatno keeps everything in one SQLite file, including the issued PDFs. A
backup is a consistent copy of that file plus a readable copy of every issued
document, written to a folder you choose. Pick a folder on another disk or a
synced folder; a backup on the same disk does not survive a disk failure.

## Set up

```sh
splatno backup --set-dir /media/backup-disk/splatno      # the folder must exist
splatno backup --set-dir D:\Backups\Splatno --keep-daily 30 --keep-monthly 12
```

The folder must already exist. If it is on an external disk that is not
connected, Splatno refuses to back up instead of quietly creating the folder
on the main disk.

Then schedule `splatno run-due` once a day (see [scheduling.md](scheduling.md)).
It makes one backup per day; the desktop app will also back up when it
closes.

## Commands

| Command | What it does |
| --- | --- |
| `splatno backup` | Back up now, then apply retention |
| `splatno backup --to DIR` | Same, into another folder (for a one-off copy) |
| `splatno backup --list` | List snapshots, oldest first |
| `splatno backup --verify` | Check the live database and the newest snapshot |
| `splatno backup --verify 2026-11-02T215900Z` | Check one snapshot |
| `splatno backup --restore 2026-11-02T215900Z` | Restore a snapshot into an empty database |
| `splatno backup --restore … --force` | Restore over existing data (a safety copy is kept) |
| `splatno export --to DIR` | Export everything as JSON, CSV and files |

All of them accept `--db PATH` to work on another database file. Every
command exits with a non-zero status when it finds a problem, so a scheduler
or script notices.

## What is in the backup folder

```text
<backup folder>/
  snapshots/
    2026-11-02T215900Z/   one folder per backup, named by UTC time
      splatno.db          complete database, opens in any SQLite tool
      manifest.json       sizes and SHA-256 hashes of everything
  documents/
    20260001.pdf          every issued PDF (and ISDOC), shared by all snapshots
```

- Snapshots are taken with SQLite's `VACUUM INTO`, which writes a consistent
  copy while the app keeps running
  ([SQLite docs](https://www.sqlite.org/lang_vacuum.html#vacuuminto)). Copying
  the `.db` file by hand is not safe while Splatno is open, because recent
  changes may still be in the `-wal` file.
- A snapshot is written into a `.tmp-…` folder and renamed when complete, so a
  folder with a proper name is always a finished snapshot.
- Document files are never overwritten or deleted. If a name is already
  taken by different content, the new copy gets part of its hash in the name.
- On Linux and macOS all files are created readable by your user only.
- If you use [bank sync](bank-sync.md), the database also holds downloaded
  movements: names and account numbers of counterparties, amounts, messages.
  The bank token is never in a backup; enter it again after restoring on
  another computer.
- Backups are not encrypted. Keep them on a disk or service you trust, or on
  an encrypted volume.

## Retention

After each backup Splatno deletes old snapshots, following the same rule as
restic's `--keep-daily` and `--keep-monthly`
([restic docs](https://restic.readthedocs.io/en/stable/060_forget.html)):

- the newest snapshot of each of the last 30 days that have one, and
- the newest snapshot of each of the last 12 months that have one.

Days and months are counted in UTC. Two safety rules come on top:

- The newest snapshot is never deleted.
- A snapshot that holds an issued invoice from the last 10 years which the
  newest snapshot does not have is never deleted. Issued invoices cannot be
  removed from the database, so this only matters after restoring an older
  backup, but it guarantees that nothing issued is lost to retention. Ten
  years is the longest Czech retention period for tax documents (§ 35 of the
  VAT act; see the spec's legal references).

The `documents/` folder is never pruned. Folders that are not snapshots are
never touched.

## Verify

`splatno backup --verify` checks:

1. the live database: SQLite `integrity_check`, and the SHA-256 of every
   stored document against the hash recorded when it was issued;
2. the snapshot: manifest format, size and SHA-256 of `splatno.db`,
   `integrity_check`, schema version, the list of issued invoices, every
   stored document's hash, and every file in `documents/`.

A damaged file in `documents/` is reported but does not stop a restore,
because the database holds the documents too.

## Restore

```sh
splatno backup --restore 2026-11-02T215900Z            # uses the configured folder
splatno backup --restore /path/to/snapshots/2026-11-02T215900Z
splatno --db ~/new/splatno.db backup --restore 2026-11-02T215900Z --to /media/backup-disk/splatno
```

Restore first verifies the snapshot and refuses one that fails, or one made
by a newer Splatno. If the target database already has data, it needs
`--force`, and the current data is first saved next to it as
`splatno.db.before-restore-<time>`. The copy uses SQLite's online backup API
([SQLite docs](https://www.sqlite.org/backup.html)), so another open Splatno
window sees either the old or the new data, never a mix. An older snapshot is
migrated to the current schema, and the restore is recorded in the audit log.

Test a restore once a quarter, for example into a scratch file with
`--db /tmp/restore-test.db`: a backup that has never been restored is only a
hope.

## Export

`splatno export --to DIR` creates `DIR/splatno-export-<time>/` with:

- `splatno-export.json`: every table with exact values, the format to keep or
  to import elsewhere (with [bank sync](bank-sync.md) also the connections,
  movements and confirmed payments, never the token);
- `contacts.csv`, `invoices.csv`, `invoice_lines.csv`, `bank_movements.csv`
  and `audit_log.csv`: UTF-8, comma-separated, amounts like `1234.50`, for
  spreadsheets;
- `documents/`: every issued PDF and ISDOC file.

Text cells that start with `=`, `+`, `-` or `@` are prefixed with `'` so a
spreadsheet does not run them as formulas
([OWASP, CSV Injection](https://owasp.org/www-community/attacks/CSV_Injection)).
The JSON file keeps the original text.
