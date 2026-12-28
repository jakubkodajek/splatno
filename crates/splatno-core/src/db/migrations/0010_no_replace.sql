-- Issued invoices, their lines and documents, and the audit log cannot be
-- replaced either.
--
-- INSERT OR REPLACE deletes the conflicting row without firing the delete
-- triggers of 0001 (recursive_triggers is off), so an insert that conflicts
-- with a protected row is refused here, as 0008 and 0009 do for their tables.
-- UPDATE OR REPLACE does the same when a draft, or a line of one, is given a
-- key that an issued row has. Splatno itself runs no such statement.

-- The id is TEXT, so the table also has a hidden rowid that can conflict.
CREATE TRIGGER invoices_no_replace
BEFORE INSERT ON invoices
WHEN EXISTS (SELECT 1 FROM invoices
             WHERE status <> 'draft'
               AND (id = NEW.id OR number = NEW.number OR rowid = NEW.rowid))
BEGIN
    SELECT RAISE(ABORT, 'invoice_locked: issued invoices are immutable');
END;

-- Not "UPDATE OF id": a changed rowid would not fire that.
CREATE TRIGGER invoices_no_replace_update
BEFORE UPDATE ON invoices
WHEN (NEW.id IS NOT OLD.id OR NEW.rowid IS NOT OLD.rowid)
 AND EXISTS (SELECT 1 FROM invoices
             WHERE status <> 'draft' AND rowid <> OLD.rowid
               AND (id = NEW.id OR rowid = NEW.rowid))
BEGIN
    SELECT RAISE(ABORT, 'invoice_locked: issued invoices are immutable');
END;

-- A code of its own: issuing with a rewound number sequence ends here too,
-- before the UNIQUE constraint is checked (db/invoices.rs, mark_issued).
CREATE TRIGGER invoices_no_replace_number
BEFORE UPDATE OF number ON invoices
WHEN NEW.number IS NOT OLD.number
 AND EXISTS (SELECT 1 FROM invoices
             WHERE status <> 'draft' AND rowid <> OLD.rowid AND number = NEW.number)
BEGIN
    SELECT RAISE(ABORT, 'invoice_number_taken: an issued invoice has this number');
END;

-- A line with the same (invoice_id, position) is already refused by
-- invoice_lines_freeze_insert (0001); this covers moving a row by its id.
CREATE TRIGGER invoice_lines_no_replace
BEFORE INSERT ON invoice_lines
WHEN EXISTS (SELECT 1 FROM invoice_lines
             JOIN invoices ON invoices.id = invoice_lines.invoice_id
             WHERE invoice_lines.id = NEW.id AND invoices.status <> 'draft')
BEGIN
    SELECT RAISE(ABORT, 'invoice_locked: lines of an issued invoice are immutable');
END;

-- A line's (invoice_id, position) cannot move into an issued invoice
-- (invoice_lines_freeze_update, 0001); this covers taking a line's id,
-- also under its other name, rowid, which "UPDATE OF id" would miss.
CREATE TRIGGER invoice_lines_no_replace_update
BEFORE UPDATE ON invoice_lines
WHEN NEW.id IS NOT OLD.id
 AND EXISTS (SELECT 1 FROM invoice_lines
             JOIN invoices ON invoices.id = invoice_lines.invoice_id
             WHERE invoice_lines.id = NEW.id AND invoices.status <> 'draft')
BEGIN
    SELECT RAISE(ABORT, 'invoice_locked: lines of an issued invoice are immutable');
END;

CREATE TRIGGER invoice_documents_no_replace
BEFORE INSERT ON invoice_documents
WHEN EXISTS (SELECT 1 FROM invoice_documents
             WHERE id = NEW.id OR (invoice_id = NEW.invoice_id AND kind = NEW.kind))
BEGIN
    SELECT RAISE(ABORT, 'document_immutable: stored once per invoice (UNIQUE invoice_id, kind)');
END;

CREATE TRIGGER audit_log_no_replace
BEFORE INSERT ON audit_log
WHEN EXISTS (SELECT 1 FROM audit_log WHERE id = NEW.id)
BEGIN
    SELECT RAISE(ABORT, 'audit_log_append_only');
END;
