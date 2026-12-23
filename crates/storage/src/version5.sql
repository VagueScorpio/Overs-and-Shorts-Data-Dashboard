-- Version 5: pages of scans, which have a picture and no text of their own.

CREATE TABLE page (
    document_id INTEGER NOT NULL REFERENCES document(id) ON DELETE CASCADE,
    -- Counted from 1.
    number      INTEGER NOT NULL CHECK (number > 0),
    -- "waiting" is not read yet. Only the user makes a page "checked".
    state       TEXT NOT NULL CHECK (state IN ('waiting', 'read', 'checked')),
    -- How the picture was tidied, as JSON. The file itself never changes.
    recipe      TEXT NOT NULL DEFAULT '',
    body        TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (document_id, number)
) STRICT;

-- The page, and the part of it, that a figure was read from, as JSON.
ALTER TABLE volume ADD COLUMN region TEXT NOT NULL DEFAULT '';
ALTER TABLE field_value ADD COLUMN region TEXT NOT NULL DEFAULT '';

-- These can be read now, so the old explanations no longer hold.
UPDATE document SET problem = '' WHERE problem IN (
    'This is a picture, so its text cannot be searched.',
    'No text was found. This may be a scan, which is a picture of a page.');
