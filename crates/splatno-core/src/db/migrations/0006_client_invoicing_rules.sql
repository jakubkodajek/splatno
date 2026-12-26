-- Per-customer invoicing rules that many Czech companies give their
-- contractors: payment due a number of days after the invoice is delivered
-- (not after it is issued), an invoice for a month sent by a day of the next
-- month, a mileage rate for travel billed as cash expenses, and details that
-- go into the e-mail instead of onto the invoice.

-- Contact settings. All optional; the defaults keep the old behaviour.
ALTER TABLE contacts
    ADD COLUMN due_from_delivery INTEGER NOT NULL DEFAULT 0
    CHECK (due_from_delivery IN (0, 1));
-- The invoice for a month is sent by this day of the following month.
ALTER TABLE contacts
    ADD COLUMN send_by_day INTEGER CHECK (send_by_day BETWEEN 1 AND 28);
-- CZK per km in minor units (4 Kč/km = 400).
ALTER TABLE contacts
    ADD COLUMN mileage_rate_minor INTEGER
    CHECK (mileage_rate_minor BETWEEN 0 AND 10000000);

-- Invoice fields. `due_from_delivery` is copied from the contact into the
-- draft and frozen at issue (trigger below). `delivered_on` is the day the
-- invoice reached the customer; it is set after issue, like `sent_at`.
-- `email_note` is never printed: it is appended to the e-mail text.
ALTER TABLE invoices
    ADD COLUMN due_from_delivery INTEGER NOT NULL DEFAULT 0
    CHECK (due_from_delivery IN (0, 1));
ALTER TABLE invoices ADD COLUMN delivered_on TEXT;
ALTER TABLE invoices ADD COLUMN email_note TEXT NOT NULL DEFAULT '';

-- The payment terms and the e-mail note of an issued invoice never change,
-- like every other field it was issued with.
CREATE TRIGGER invoices_freeze_client_rules
BEFORE UPDATE OF due_from_delivery, email_note ON invoices
WHEN OLD.status <> 'draft' AND (
       NEW.due_from_delivery IS NOT OLD.due_from_delivery
    OR NEW.email_note        IS NOT OLD.email_note
)
BEGIN
    SELECT RAISE(ABORT, 'invoice_locked: issued invoices are immutable');
END;

-- A draft has not been delivered to anyone.
CREATE TRIGGER invoices_delivered_only_after_issue
BEFORE UPDATE OF delivered_on ON invoices
WHEN NEW.delivered_on IS NOT NULL AND NEW.status = 'draft'
BEGIN
    SELECT RAISE(ABORT, 'invoice_not_issued');
END;
