-- Bank sync: the connection of a bank account, the movements downloaded
-- from the bank, and which invoice a movement paid.

-- Bank connection per account. No row = not connected. The token is NOT here;
-- it lives in the OS keychain. token_saved_at only tells the UI one was saved.
CREATE TABLE bank_connections (
    bank_account_id INTEGER PRIMARY KEY REFERENCES bank_accounts (id),
    provider        TEXT NOT NULL CHECK (provider IN ('none', 'fio', 'moneta', 'other')),
    token_saved_at  TEXT,
    verified_at     TEXT,
    -- Start or end of the last request, whichever is later (the bank allows
    -- one request per 30 seconds).
    last_request_at TEXT,
    last_success_at TEXT,
    -- Movements up to and including this day were downloaded (our own cursor).
    synced_to       TEXT CHECK (synced_to IS NULL OR
                      synced_to GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]'),
    -- Days nobody downloaded and the bank no longer gives out, both included.
    -- Kept until the user says they were checked by hand.
    gap_from        TEXT CHECK (gap_from IS NULL OR
                      gap_from GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]'),
    gap_to          TEXT CHECK (gap_to IS NULL OR
                      gap_to GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]'),
    -- Error codes, never messages. last_error is over once the bank accepts
    -- the token again; download_error (the movements could not be stored) only
    -- once a download succeeds. If both are set, last_error is the newer one.
    last_error        TEXT,
    last_error_at     TEXT,
    download_error    TEXT,
    download_error_at TEXT,
    updated_at      TEXT NOT NULL,
    CHECK ((last_error IS NULL) = (last_error_at IS NULL)),
    CHECK ((download_error IS NULL) = (download_error_at IS NULL)),
    CHECK ((gap_from IS NULL) = (gap_to IS NULL)),
    CHECK (gap_from IS NULL OR gap_from <= gap_to),
    CHECK (provider IN ('fio', 'moneta') OR token_saved_at IS NULL)
) STRICT;

-- Outgoing movements are stored too: a reversal can only be recognised
-- against the movement it takes back.
CREATE TABLE bank_movements (
    id                INTEGER PRIMARY KEY,
    bank_account_id   INTEGER NOT NULL REFERENCES bank_accounts (id),
    provider          TEXT NOT NULL CHECK (provider IN ('fio', 'moneta')),
    bank_ref          TEXT NOT NULL CHECK (bank_ref <> ''),  -- Fio: ID pohybu
    order_ref         TEXT,                                  -- Fio: ID pokynu
    booked_on         TEXT NOT NULL CHECK (
                        booked_on GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]'),
    amount_minor      INTEGER NOT NULL,                      -- negative = outgoing
    currency          TEXT NOT NULL CHECK (length(currency) = 3),
    variable_symbol   TEXT,
    constant_symbol   TEXT,
    specific_symbol   TEXT,
    counter_account   TEXT,
    counter_bank_code TEXT,
    counter_name      TEXT,
    message           TEXT,   -- Fio column16
    user_note         TEXT,   -- Fio column7
    payer_reference   TEXT,   -- Fio column27
    kind_text         TEXT NOT NULL DEFAULT '',  -- Fio column8, display only
    downloaded_at     TEXT NOT NULL,
    -- "Not an invoice payment", or for a confirmed payment that the bank
    -- reversed: "I have seen the notice". The only mutable column.
    dismissed_at      TEXT,
    UNIQUE (bank_account_id, provider, bank_ref)
) STRICT;

CREATE INDEX bank_movements_booked ON bank_movements (bank_account_id, booked_on);
CREATE INDEX bank_movements_order ON bank_movements (bank_account_id, order_ref)
    WHERE order_ref IS NOT NULL;

-- A confirmed payment. One movement pays one invoice; an invoice may have more
-- than one movement (a second instalment linked later).
CREATE TABLE bank_payment_links (
    movement_id INTEGER PRIMARY KEY REFERENCES bank_movements (id),
    invoice_id  TEXT NOT NULL REFERENCES invoices (id),
    match_kind  TEXT NOT NULL CHECK (match_kind IN
                  ('exact', 'check', 'vs_only', 'amount_only', 'already_paid', 'manual')),
    created_by  TEXT NOT NULL CHECK (created_by IN ('gui', 'mcp', 'cli')),
    created_at  TEXT NOT NULL
) STRICT;

CREATE INDEX bank_payment_links_invoice ON bank_payment_links (invoice_id);

-- "Do not suggest this invoice for this movement again."
CREATE TABLE bank_match_rejections (
    movement_id INTEGER NOT NULL REFERENCES bank_movements (id) ON DELETE CASCADE,
    invoice_id  TEXT NOT NULL REFERENCES invoices (id),
    created_at  TEXT NOT NULL,
    PRIMARY KEY (movement_id, invoice_id)
) STRICT;

-- What the bank reported never changes; only dismissed_at may.
CREATE TRIGGER bank_movements_freeze
BEFORE UPDATE ON bank_movements
WHEN   NEW.id                IS NOT OLD.id
    OR NEW.bank_account_id   IS NOT OLD.bank_account_id
    OR NEW.provider          IS NOT OLD.provider
    OR NEW.bank_ref          IS NOT OLD.bank_ref
    OR NEW.order_ref         IS NOT OLD.order_ref
    OR NEW.booked_on         IS NOT OLD.booked_on
    OR NEW.amount_minor      IS NOT OLD.amount_minor
    OR NEW.currency          IS NOT OLD.currency
    OR NEW.variable_symbol   IS NOT OLD.variable_symbol
    OR NEW.constant_symbol   IS NOT OLD.constant_symbol
    OR NEW.specific_symbol   IS NOT OLD.specific_symbol
    OR NEW.counter_account   IS NOT OLD.counter_account
    OR NEW.counter_bank_code IS NOT OLD.counter_bank_code
    OR NEW.counter_name      IS NOT OLD.counter_name
    OR NEW.message           IS NOT OLD.message
    OR NEW.user_note         IS NOT OLD.user_note
    OR NEW.payer_reference   IS NOT OLD.payer_reference
    OR NEW.kind_text         IS NOT OLD.kind_text
    OR NEW.downloaded_at     IS NOT OLD.downloaded_at
BEGIN
    SELECT RAISE(ABORT, 'bank_movement_immutable: a downloaded movement never changes');
END;

CREATE TRIGGER bank_movements_no_delete_linked
BEFORE DELETE ON bank_movements
WHEN EXISTS (SELECT 1 FROM bank_payment_links WHERE movement_id = OLD.id)
BEGIN
    SELECT RAISE(ABORT, 'bank_movement_immutable: an invoice was paid with it');
END;

-- INSERT OR REPLACE deletes the conflicting row without firing the delete
-- trigger (recursive_triggers is off), so replacing a movement, linked or
-- not, or a link is refused here.
CREATE TRIGGER bank_movements_no_replace
BEFORE INSERT ON bank_movements
WHEN EXISTS (SELECT 1 FROM bank_movements
             WHERE id = NEW.id
                OR (bank_account_id = NEW.bank_account_id
                    AND provider = NEW.provider
                    AND bank_ref = NEW.bank_ref))
BEGIN
    SELECT RAISE(ABORT, 'bank_movement_immutable: the movement is already stored');
END;

CREATE TRIGGER bank_payment_links_no_replace
BEFORE INSERT ON bank_payment_links
WHEN EXISTS (SELECT 1 FROM bank_payment_links WHERE movement_id = NEW.movement_id)
BEGIN
    SELECT RAISE(ABORT, 'bank_link_immutable: the movement already paid an invoice');
END;

-- Only an incoming movement can pay, and only an issued invoice can be paid.
-- NOT EXISTS also refuses a NULL movement_id: SQLite would fill in the next
-- row id, which a BEFORE trigger does not see.
CREATE TRIGGER bank_payment_links_check
BEFORE INSERT ON bank_payment_links
WHEN NOT EXISTS (SELECT 1 FROM bank_movements
                 WHERE id = NEW.movement_id AND amount_minor > 0)
  OR EXISTS (SELECT 1 FROM invoices
             WHERE id = NEW.invoice_id
               AND (status IN ('draft', 'cancelled') OR kind = 'credit_note'))
BEGIN
    SELECT RAISE(ABORT, 'bank_link_invalid: not an incoming payment of an issued invoice');
END;

CREATE TRIGGER bank_payment_links_no_update
BEFORE UPDATE ON bank_payment_links
BEGIN
    SELECT RAISE(ABORT, 'bank_link_immutable: a confirmed payment is final');
END;

CREATE TRIGGER bank_payment_links_no_delete
BEFORE DELETE ON bank_payment_links
BEGIN
    SELECT RAISE(ABORT, 'bank_link_immutable: a confirmed payment is final');
END;
