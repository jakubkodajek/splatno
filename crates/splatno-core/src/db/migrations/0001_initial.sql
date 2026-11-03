-- Splatno initial schema.
--
-- Conventions:
--   * Money is stored as INTEGER minor units (haléře, cents) in *_minor columns.
--   * Decimals that are not money (quantity, VAT rate, exchange rate) are TEXT.
--   * Dates are TEXT 'YYYY-MM-DD'; timestamps are TEXT in UTC.
--   * Enum-like columns are TEXT with a CHECK listing every allowed value.
--     The same strings live in the Rust enums (see src/domain).
--   * Every table is STRICT, so SQLite rejects values of the wrong type.

-- Supplier profile. Exactly one row (id = 1).
CREATE TABLE profile (
    id                INTEGER PRIMARY KEY CHECK (id = 1),
    name              TEXT    NOT NULL DEFAULT '',
    street            TEXT    NOT NULL DEFAULT '',
    city              TEXT    NOT NULL DEFAULT '',
    postal_code       TEXT    NOT NULL DEFAULT '',
    country           TEXT    NOT NULL DEFAULT 'CZ',
    ico               TEXT,
    dic               TEXT,
    registration_note TEXT    NOT NULL DEFAULT '',
    email             TEXT,
    phone             TEXT,
    default_due_days  INTEGER NOT NULL DEFAULT 14 CHECK (default_due_days BETWEEN 0 AND 365),
    number_pattern    TEXT    NOT NULL DEFAULT '{YYYY}{NNNN}',
    updated_at        TEXT    NOT NULL
) STRICT;

-- VAT mode changes over time. The mode valid on a date is the row with the
-- latest effective_from that is not after that date.
CREATE TABLE vat_mode_history (
    id             INTEGER PRIMARY KEY,
    mode           TEXT NOT NULL CHECK (mode IN ('non_payer', 'payer', 'identified')),
    effective_from TEXT NOT NULL UNIQUE,
    created_at     TEXT NOT NULL
) STRICT;

CREATE TABLE bank_accounts (
    id             INTEGER PRIMARY KEY,
    label          TEXT    NOT NULL DEFAULT '',
    account_number TEXT    NOT NULL,
    bank_code      TEXT    NOT NULL,
    iban           TEXT,
    currency       TEXT    NOT NULL CHECK (currency IN ('CZK', 'EUR')),
    is_default     INTEGER NOT NULL DEFAULT 0 CHECK (is_default IN (0, 1)),
    created_at     TEXT    NOT NULL
) STRICT;

-- At most one default account per currency.
CREATE UNIQUE INDEX bank_accounts_one_default_per_currency
    ON bank_accounts (currency) WHERE is_default = 1;

CREATE TABLE contacts (
    id               INTEGER PRIMARY KEY,
    name             TEXT NOT NULL,
    ico              TEXT,
    dic              TEXT,
    street           TEXT NOT NULL DEFAULT '',
    city             TEXT NOT NULL DEFAULT '',
    postal_code      TEXT NOT NULL DEFAULT '',
    country          TEXT NOT NULL DEFAULT 'CZ',
    email            TEXT,
    default_due_days INTEGER CHECK (default_due_days BETWEEN 0 AND 365),
    language         TEXT NOT NULL DEFAULT 'cs' CHECK (language IN ('cs', 'en')),
    ares_snapshot    TEXT,
    ares_fetched_at  TEXT,
    created_at       TEXT NOT NULL,
    updated_at       TEXT NOT NULL
) STRICT;

CREATE INDEX contacts_ico ON contacts (ico);

CREATE TABLE invoices (
    id                  TEXT    PRIMARY KEY,
    number              TEXT    UNIQUE,
    status              TEXT    NOT NULL DEFAULT 'draft'
                        CHECK (status IN ('draft', 'issued', 'partially_paid', 'paid', 'cancelled')),
    kind                TEXT    NOT NULL DEFAULT 'invoice' CHECK (kind IN ('invoice', 'credit_note')),
    original_invoice_id TEXT    REFERENCES invoices (id),
    contact_id          INTEGER REFERENCES contacts (id),
    supplier_snapshot   TEXT,
    customer_snapshot   TEXT,
    issue_date          TEXT,
    taxable_supply_date TEXT,
    due_days            INTEGER NOT NULL CHECK (due_days BETWEEN 0 AND 365),
    due_date            TEXT,
    variable_symbol     TEXT,
    currency            TEXT    NOT NULL DEFAULT 'CZK' CHECK (currency IN ('CZK', 'EUR')),
    exchange_rate       TEXT,
    language            TEXT    NOT NULL DEFAULT 'cs' CHECK (language IN ('cs', 'en')),
    note                TEXT    NOT NULL DEFAULT '',
    total_base_minor    INTEGER NOT NULL DEFAULT 0,
    total_vat_minor     INTEGER NOT NULL DEFAULT 0,
    total_minor         INTEGER NOT NULL DEFAULT 0,
    -- Incremented on every draft change; a pending approval remembers the
    -- revision it was requested for and is refused if the draft moved on.
    revision            INTEGER NOT NULL DEFAULT 1,
    created_by          TEXT    NOT NULL CHECK (created_by IN ('gui', 'mcp', 'cli')),
    created_at          TEXT    NOT NULL,
    updated_at          TEXT    NOT NULL,
    issued_at           TEXT,
    sent_at             TEXT,
    paid_at             TEXT,
    -- Anything past draft has a number and frozen dates and snapshots.
    CHECK (status = 'draft' OR (number IS NOT NULL AND issue_date IS NOT NULL
           AND due_date IS NOT NULL AND supplier_snapshot IS NOT NULL
           AND customer_snapshot IS NOT NULL AND issued_at IS NOT NULL)),
    CHECK (kind = 'invoice' OR original_invoice_id IS NOT NULL)
) STRICT;

CREATE INDEX invoices_status ON invoices (status);
CREATE INDEX invoices_contact ON invoices (contact_id);
CREATE INDEX invoices_issue_date ON invoices (issue_date);

CREATE TABLE invoice_lines (
    id               INTEGER PRIMARY KEY,
    invoice_id       TEXT    NOT NULL REFERENCES invoices (id) ON DELETE CASCADE,
    position         INTEGER NOT NULL,
    description      TEXT    NOT NULL,
    quantity         TEXT    NOT NULL,
    unit             TEXT    NOT NULL DEFAULT '',
    unit_price_minor INTEGER NOT NULL,
    vat_rate         TEXT,
    line_total_minor INTEGER NOT NULL,
    UNIQUE (invoice_id, position)
) STRICT;

-- Numbering. One counter per series and year; the pattern is copied from the
-- profile when a year starts, so changing the pattern mid-year has no effect
-- until the next year.
CREATE TABLE number_sequences (
    series     TEXT    NOT NULL CHECK (series IN ('invoice', 'credit_note')),
    year       INTEGER NOT NULL,
    pattern    TEXT    NOT NULL,
    next_value INTEGER NOT NULL CHECK (next_value >= 1),
    PRIMARY KEY (series, year)
) STRICT;

-- Generated documents (issued PDF/A, ISDOC) stored in the database itself,
-- so the database plus its backup is the complete archive. Rows are written
-- once and never changed or deleted.
CREATE TABLE invoice_documents (
    id         INTEGER PRIMARY KEY,
    invoice_id TEXT NOT NULL REFERENCES invoices (id),
    kind       TEXT NOT NULL CHECK (kind IN ('pdf', 'isdoc')),
    content    BLOB NOT NULL,
    sha256     TEXT NOT NULL,
    created_at TEXT NOT NULL,
    UNIQUE (invoice_id, kind)
) STRICT;

-- Requests from MCP (or CLI) that only the GUI may approve or reject.
CREATE TABLE pending_actions (
    id              TEXT PRIMARY KEY,
    action          TEXT NOT NULL CHECK (action IN ('issue', 'send', 'cancel')),
    invoice_id      TEXT NOT NULL REFERENCES invoices (id) ON DELETE CASCADE,
    payload         TEXT NOT NULL DEFAULT '{}',
    -- invoices.revision at the time of the request.
    draft_revision  INTEGER NOT NULL,
    -- SHA-256 of everything the issued invoice would print (draft, lines,
    -- customer, supplier, bank account, VAT mode), see service/approvals.rs.
    draft_sha256    TEXT    NOT NULL,
    requested_by    TEXT NOT NULL CHECK (requested_by IN ('gui', 'mcp', 'cli')),
    created_at      TEXT NOT NULL,
    state           TEXT NOT NULL DEFAULT 'pending' CHECK (state IN ('pending', 'approved', 'rejected')),
    decided_at      TEXT,
    decision_reason TEXT,
    CHECK ((state = 'pending') = (decided_at IS NULL))
) STRICT;

-- One open request per invoice and action.
CREATE UNIQUE INDEX pending_actions_one_open
    ON pending_actions (invoice_id, action) WHERE state = 'pending';

CREATE TABLE audit_log (
    id        INTEGER PRIMARY KEY AUTOINCREMENT,
    at        TEXT NOT NULL,
    actor     TEXT NOT NULL CHECK (actor IN ('gui', 'mcp', 'cli')),
    entity    TEXT NOT NULL,
    entity_id TEXT NOT NULL,
    action    TEXT NOT NULL,
    diff      TEXT NOT NULL DEFAULT '{}'
) STRICT;

CREATE INDEX audit_log_entity ON audit_log (entity, entity_id);

-- ---------------------------------------------------------------------------
-- Integrity triggers. These are the last line of defence: core checks the
-- same rules first and returns a readable error, but a bug or a manual edit
-- in an SQLite tool must still not be able to change an issued invoice.
-- ---------------------------------------------------------------------------

-- Printed and identifying columns of a non-draft invoice never change.
-- Allowed after issue: status (forward only), updated_at, sent_at, paid_at.
CREATE TRIGGER invoices_freeze_issued
BEFORE UPDATE ON invoices
WHEN OLD.status <> 'draft' AND (
       NEW.id                  IS NOT OLD.id
    OR NEW.number              IS NOT OLD.number
    OR NEW.kind                IS NOT OLD.kind
    OR NEW.original_invoice_id IS NOT OLD.original_invoice_id
    OR NEW.contact_id          IS NOT OLD.contact_id
    OR NEW.supplier_snapshot   IS NOT OLD.supplier_snapshot
    OR NEW.customer_snapshot   IS NOT OLD.customer_snapshot
    OR NEW.issue_date          IS NOT OLD.issue_date
    OR NEW.taxable_supply_date IS NOT OLD.taxable_supply_date
    OR NEW.due_days            IS NOT OLD.due_days
    OR NEW.due_date            IS NOT OLD.due_date
    OR NEW.variable_symbol     IS NOT OLD.variable_symbol
    OR NEW.currency            IS NOT OLD.currency
    OR NEW.exchange_rate       IS NOT OLD.exchange_rate
    OR NEW.language            IS NOT OLD.language
    OR NEW.note                IS NOT OLD.note
    OR NEW.total_base_minor    IS NOT OLD.total_base_minor
    OR NEW.total_vat_minor     IS NOT OLD.total_vat_minor
    OR NEW.total_minor         IS NOT OLD.total_minor
    OR NEW.created_by          IS NOT OLD.created_by
    OR NEW.created_at          IS NOT OLD.created_at
    OR NEW.issued_at           IS NOT OLD.issued_at
    OR NEW.revision            IS NOT OLD.revision
)
BEGIN
    SELECT RAISE(ABORT, 'invoice_locked: issued invoices are immutable');
END;

-- Status moves forward only. Allowed transitions, all in one place:
--   draft          -> issued
--   issued         -> partially_paid, paid, cancelled
--   partially_paid -> paid, cancelled
--   paid           -> cancelled  (credit note after payment, refund)
CREATE TRIGGER invoices_status_forward_only
BEFORE UPDATE OF status ON invoices
WHEN NEW.status <> OLD.status AND NOT (
       (OLD.status = 'draft'          AND NEW.status = 'issued')
    OR (OLD.status = 'issued'         AND NEW.status IN ('partially_paid', 'paid', 'cancelled'))
    OR (OLD.status = 'partially_paid' AND NEW.status IN ('paid', 'cancelled'))
    OR (OLD.status = 'paid'           AND NEW.status = 'cancelled')
)
BEGIN
    SELECT RAISE(ABORT, 'invalid_status_transition');
END;

CREATE TRIGGER invoices_no_delete_issued
BEFORE DELETE ON invoices
WHEN OLD.status <> 'draft'
BEGIN
    SELECT RAISE(ABORT, 'invoice_locked: issued invoices are never deleted');
END;

CREATE TRIGGER invoice_lines_freeze_insert
BEFORE INSERT ON invoice_lines
WHEN (SELECT status FROM invoices WHERE id = NEW.invoice_id) <> 'draft'
BEGIN
    SELECT RAISE(ABORT, 'invoice_locked: lines of an issued invoice are immutable');
END;

CREATE TRIGGER invoice_lines_freeze_update
BEFORE UPDATE ON invoice_lines
WHEN (SELECT status FROM invoices WHERE id = OLD.invoice_id) <> 'draft'
  OR (SELECT status FROM invoices WHERE id = NEW.invoice_id) <> 'draft'
BEGIN
    SELECT RAISE(ABORT, 'invoice_locked: lines of an issued invoice are immutable');
END;

CREATE TRIGGER invoice_lines_freeze_delete
BEFORE DELETE ON invoice_lines
WHEN (SELECT status FROM invoices WHERE id = OLD.invoice_id) <> 'draft'
BEGIN
    SELECT RAISE(ABORT, 'invoice_locked: lines of an issued invoice are immutable');
END;

-- Documents belong to issued invoices only (drafts get live previews instead).
CREATE TRIGGER invoice_documents_not_for_drafts
BEFORE INSERT ON invoice_documents
WHEN (SELECT status FROM invoices WHERE id = NEW.invoice_id) = 'draft'
BEGIN
    SELECT RAISE(ABORT, 'invoice_is_draft: documents are stored only for issued invoices');
END;

CREATE TRIGGER invoice_documents_no_update
BEFORE UPDATE ON invoice_documents
BEGIN
    SELECT RAISE(ABORT, 'document_immutable');
END;

CREATE TRIGGER invoice_documents_no_delete
BEFORE DELETE ON invoice_documents
BEGIN
    SELECT RAISE(ABORT, 'document_immutable');
END;

-- A decided pending action is final.
CREATE TRIGGER pending_actions_final
BEFORE UPDATE ON pending_actions
WHEN OLD.state <> 'pending'
BEGIN
    SELECT RAISE(ABORT, 'pending_action_decided: a decided request cannot change');
END;

-- The audit log is append-only.
CREATE TRIGGER audit_log_no_update
BEFORE UPDATE ON audit_log
BEGIN
    SELECT RAISE(ABORT, 'audit_log_append_only');
END;

CREATE TRIGGER audit_log_no_delete
BEFORE DELETE ON audit_log
BEGIN
    SELECT RAISE(ABORT, 'audit_log_append_only');
END;
