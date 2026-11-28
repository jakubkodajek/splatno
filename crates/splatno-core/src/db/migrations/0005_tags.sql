-- User-defined invoice tags (name, icon, colour) and which invoice has which.
-- Same conventions as 0001_initial.sql.
--
-- Tags are never printed, so they are deliberately outside the immutability
-- triggers: an issued invoice can gain or lose a tag. invoice_tags holds no
-- invoice data, only the pairing, and invoices_freeze_issued still guards
-- every printed column.

CREATE TABLE tags (
    id         INTEGER PRIMARY KEY,
    -- NOCASE folds ASCII only; core also compares names case-insensitively
    -- with full Unicode rules before writing.
    name       TEXT    NOT NULL COLLATE NOCASE UNIQUE
               CHECK (length(name) BETWEEN 1 AND 40),
    -- The icon set grows with the desktop app, so only the shape is checked
    -- here; core refuses names it does not know.
    icon       TEXT    NOT NULL
               CHECK (length(icon) BETWEEN 1 AND 32 AND icon NOT GLOB '*[^a-z_]*'),
    color      TEXT    NOT NULL
               CHECK (color IN ('gray', 'red', 'orange', 'amber', 'green', 'teal',
                                'blue', 'violet', 'pink')),
    created_at TEXT    NOT NULL,
    updated_at TEXT    NOT NULL
) STRICT;

-- Deleting a draft or a tag removes its pairings. Issued invoices are never
-- deleted (invoices_no_delete_issued), so their pairings go only with a tag.
CREATE TABLE invoice_tags (
    invoice_id TEXT    NOT NULL REFERENCES invoices (id) ON DELETE CASCADE,
    tag_id     INTEGER NOT NULL REFERENCES tags (id) ON DELETE CASCADE,
    PRIMARY KEY (invoice_id, tag_id)
) STRICT, WITHOUT ROWID;

CREATE INDEX invoice_tags_tag ON invoice_tags (tag_id);

-- At most three tags per invoice (MAX_TAGS_PER_INVOICE in domain/tag.rs);
-- core refuses more first with a readable issue.
CREATE TRIGGER invoice_tags_at_most_three
BEFORE INSERT ON invoice_tags
WHEN (SELECT COUNT(*) FROM invoice_tags WHERE invoice_id = NEW.invoice_id) >= 3
BEGIN
    SELECT RAISE(ABORT, 'too_many_tags: an invoice carries at most three tags');
END;
