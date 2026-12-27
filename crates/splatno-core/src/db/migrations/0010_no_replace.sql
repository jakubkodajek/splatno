-- Issued invoices, their lines and documents, and the audit log cannot be
-- replaced either.
--
-- INSERT OR REPLACE deletes the conflicting row without firing the delete
-- triggers of 0001 (recursive_triggers is off), so an insert that conflicts
-- with a protected row is refused here, as 0008 and 0009 do for their tables.
-- Splatno itself never inserts such a row.

CREATE TRIGGER invoices_no_replace
BEFORE INSERT ON invoices
WHEN EXISTS (SELECT 1 FROM invoices
             WHERE status <> 'draft' AND (id = NEW.id OR number = NEW.number))
BEGIN
    SELECT RAISE(ABORT, 'invoice_locked: issued invoices are immutable');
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
