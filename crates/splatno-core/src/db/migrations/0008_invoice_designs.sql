-- Invoice designs (the look of an invoice, chosen per customer).
--
-- A design is imported from a file and never changed afterwards: to change
-- a look, import the edited file as a new design. Issued invoices remember
-- the design they were printed with, so a design they use is never deleted.

CREATE TABLE invoice_designs (
    -- AUTOINCREMENT: a deleted design's id is never reused, so audit
    -- entries and cached previews always mean one design.
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    name        TEXT    NOT NULL,
    -- DesignSpec as JSON (layout, font, colours, texts), without the logo.
    spec        TEXT    NOT NULL,
    logo_format TEXT    CHECK (logo_format IN ('png', 'jpg', 'svg')),
    logo        BLOB,
    -- SHA-256 of spec and logo; the same file imported twice is one design.
    sha256      TEXT    NOT NULL UNIQUE,
    created_at  TEXT    NOT NULL,
    CHECK ((logo IS NULL) = (logo_format IS NULL))
) STRICT;

-- The design a customer's invoices use; NULL is the built-in look.
ALTER TABLE contacts ADD COLUMN design_id INTEGER REFERENCES invoice_designs (id);

-- The design an issued invoice was printed with; set in the issue
-- transaction, NULL for the built-in look and for invoices issued before
-- designs existed.
ALTER TABLE invoices ADD COLUMN design_id INTEGER REFERENCES invoice_designs (id);

CREATE INDEX contacts_design ON contacts (design_id);
CREATE INDEX invoices_design ON invoices (design_id);

-- invoices_freeze_issued (0001) cannot be edited, so the new printed
-- column gets its own trigger.
CREATE TRIGGER invoices_freeze_design
BEFORE UPDATE OF design_id ON invoices
WHEN OLD.status <> 'draft' AND NEW.design_id IS NOT OLD.design_id
BEGIN
    SELECT RAISE(ABORT, 'invoice_locked: issued invoices are immutable');
END;

CREATE TRIGGER invoice_designs_no_update
BEFORE UPDATE ON invoice_designs
BEGIN
    SELECT RAISE(ABORT, 'design_immutable: import a new design instead');
END;

-- INSERT OR REPLACE would delete a conflicting row (same id or same
-- sha256) without firing the delete trigger (recursive_triggers is off),
-- so an insert that conflicts with either is refused.
CREATE TRIGGER invoice_designs_no_replace
BEFORE INSERT ON invoice_designs
WHEN EXISTS (SELECT 1 FROM invoice_designs WHERE id = NEW.id OR sha256 = NEW.sha256)
BEGIN
    SELECT RAISE(ABORT, 'design_immutable: import a new design instead');
END;

CREATE TRIGGER invoice_designs_no_delete_used
BEFORE DELETE ON invoice_designs
WHEN EXISTS (SELECT 1 FROM invoices WHERE design_id = OLD.id AND status <> 'draft')
BEGIN
    SELECT RAISE(ABORT, 'design_in_use: an issued invoice was printed with it');
END;
