-- Backup settings (F21). Exactly one row (id = 1), created on first save.
--
-- target_dir is an absolute path chosen by the user, ideally on another disk
-- or a synced folder. NULL means backups are not configured yet, and
-- `splatno run-due` skips the backup step.
CREATE TABLE backup_settings (
    id           INTEGER PRIMARY KEY CHECK (id = 1),
    target_dir   TEXT,
    keep_daily   INTEGER NOT NULL DEFAULT 30 CHECK (keep_daily BETWEEN 1 AND 366),
    keep_monthly INTEGER NOT NULL DEFAULT 12 CHECK (keep_monthly BETWEEN 0 AND 120),
    updated_at   TEXT    NOT NULL
) STRICT;
