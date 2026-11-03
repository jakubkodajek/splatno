-- Recurring templates (F16). A template produces drafts on a monthly
-- schedule; it never issues anything. Same conventions as 0001_initial.sql.

CREATE TABLE recurring_templates (
    id              INTEGER PRIMARY KEY,
    name            TEXT    NOT NULL,
    contact_id      INTEGER NOT NULL REFERENCES contacts (id),
    -- 1-31; a day the month lacks becomes its last day.
    day_of_month    INTEGER NOT NULL CHECK (day_of_month BETWEEN 1 AND 31),
    interval_months INTEGER NOT NULL DEFAULT 1 CHECK (interval_months BETWEEN 1 AND 12),
    starts_on       TEXT    NOT NULL,
    ends_on         TEXT,
    active          INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    -- NULL once ends_on has passed.
    next_run_on     TEXT,
    last_run_on     TEXT,
    due_days        INTEGER CHECK (due_days BETWEEN 0 AND 365),
    currency        TEXT    CHECK (currency IN ('CZK', 'EUR')),
    language        TEXT    CHECK (language IN ('cs', 'en')),
    -- May contain {MM}, {YYYY}, {PREV_MM}, {PREV_YYYY}.
    note            TEXT    NOT NULL DEFAULT '',
    created_by      TEXT    NOT NULL CHECK (created_by IN ('gui', 'mcp', 'cli')),
    created_at      TEXT    NOT NULL,
    updated_at      TEXT    NOT NULL,
    CHECK (ends_on IS NULL OR ends_on >= starts_on)
) STRICT;

CREATE INDEX recurring_templates_due ON recurring_templates (next_run_on) WHERE active = 1;

-- Same shape as invoice_lines, so a draft is a plain copy.
CREATE TABLE recurring_template_lines (
    id               INTEGER PRIMARY KEY,
    template_id      INTEGER NOT NULL REFERENCES recurring_templates (id) ON DELETE CASCADE,
    position         INTEGER NOT NULL,
    description      TEXT    NOT NULL,
    quantity         TEXT    NOT NULL,
    unit             TEXT    NOT NULL DEFAULT '',
    unit_price_minor INTEGER NOT NULL,
    vat_rate         TEXT,
    UNIQUE (template_id, position)
) STRICT;

-- One row per occurrence a draft was created for. The UNIQUE constraint makes
-- a second draft for the same occurrence impossible, even if two processes
-- run `run-due` at once. When the user deletes the draft the row stays (with
-- invoice_id NULL), so a deliberately deleted draft is not created again.
CREATE TABLE recurring_runs (
    id            INTEGER PRIMARY KEY,
    template_id   INTEGER NOT NULL REFERENCES recurring_templates (id) ON DELETE CASCADE,
    occurrence_on TEXT    NOT NULL,
    invoice_id    TEXT    REFERENCES invoices (id) ON DELETE SET NULL,
    created_at    TEXT    NOT NULL,
    UNIQUE (template_id, occurrence_on)
) STRICT;

CREATE INDEX recurring_runs_invoice ON recurring_runs (invoice_id);
