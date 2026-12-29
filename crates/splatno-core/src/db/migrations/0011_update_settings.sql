-- In-app updates (ADR-0004): whether the desktop app looks for a new version
-- when it starts. No row = never saved, so the default (on) applies.
CREATE TABLE update_settings (
    id             INTEGER PRIMARY KEY CHECK (id = 1),
    check_on_start INTEGER NOT NULL DEFAULT 1 CHECK (check_on_start IN (0, 1)),
    updated_at     TEXT NOT NULL
) STRICT;
