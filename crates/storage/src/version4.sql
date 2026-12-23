-- Version 4: what the user adds. None of it belongs to an import, so taking an
-- import back leaves it alone.

-- Attached files, byte for byte, and the text found in them.
CREATE TABLE document (
    id       INTEGER PRIMARY KEY AUTOINCREMENT,
    name     TEXT NOT NULL,
    sha256   BLOB NOT NULL UNIQUE CHECK (length(sha256) = 32),
    content  BLOB NOT NULL,
    body     TEXT NOT NULL,
    -- Why there is no text, or empty.
    problem  TEXT NOT NULL,
    added_at TEXT NOT NULL
) STRICT;

-- "span" is empty, a month (2024-03) or a day (2024-03-14).
CREATE TABLE document_link (
    id           INTEGER PRIMARY KEY,
    document_id  INTEGER NOT NULL REFERENCES document(id) ON DELETE CASCADE,
    site_id      INTEGER REFERENCES site(id),
    attendant_id INTEGER REFERENCES attendant(id),
    span         TEXT NOT NULL
) STRICT;
CREATE INDEX document_link_document ON document_link(document_id);
CREATE INDEX document_link_attendant ON document_link(attendant_id);
CREATE INDEX document_link_site ON document_link(site_id);

CREATE TABLE note (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    site_id      INTEGER REFERENCES site(id),
    attendant_id INTEGER REFERENCES attendant(id),
    span         TEXT NOT NULL,
    body         TEXT NOT NULL,
    made_at      TEXT NOT NULL,
    changed_at   TEXT
) STRICT;
CREATE INDEX note_attendant ON note(attendant_id);
CREATE INDEX note_site ON note(site_id);

CREATE TABLE info (
    attendant_id INTEGER PRIMARY KEY REFERENCES attendant(id),
    hired        TEXT,
    status       TEXT CHECK (status IN ('active', 'leave', 'left'))
) STRICT;

CREATE TABLE happening (
    id           INTEGER PRIMARY KEY,
    attendant_id INTEGER NOT NULL REFERENCES attendant(id),
    kind         TEXT NOT NULL CHECK (kind IN ('training', 'site')),
    what         TEXT NOT NULL,
    from_day     TEXT NOT NULL,
    to_day       TEXT
) STRICT;
CREATE INDEX happening_attendant ON happening(attendant_id);

-- One table read from a document. Deleting it takes back all its figures.
CREATE TABLE loading (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    document_id INTEGER NOT NULL REFERENCES document(id) ON DELETE CASCADE,
    made_at     TEXT NOT NULL
) STRICT;
CREATE INDEX loading_document ON loading(document_id);

-- The newest figure for a day counts, and older ones come back if it goes.
CREATE TABLE volume (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    site_id      INTEGER NOT NULL REFERENCES site(id),
    attendant_id INTEGER REFERENCES attendant(id),
    day          TEXT NOT NULL,
    kind         TEXT NOT NULL CHECK (kind IN ('transactions', 'dollars')),
    amount       INTEGER NOT NULL CHECK (amount >= 0),
    loading_id   INTEGER REFERENCES loading(id) ON DELETE CASCADE,
    document_id  INTEGER REFERENCES document(id) ON DELETE SET NULL,
    place        TEXT NOT NULL
) STRICT;
CREATE INDEX volume_site ON volume(site_id, day);
CREATE INDEX volume_attendant ON volume(attendant_id);
CREATE INDEX volume_loading ON volume(loading_id);
CREATE INDEX volume_document ON volume(document_id);

CREATE TABLE field (
    id    INTEGER PRIMARY KEY AUTOINCREMENT,
    name  TEXT NOT NULL UNIQUE COLLATE NOCASE,
    kind  TEXT NOT NULL CHECK (kind IN ('text', 'number', 'date', 'yesno')),
    scope TEXT NOT NULL CHECK (scope IN ('attendant', 'site', 'day', 'record'))
) STRICT;

CREATE TABLE field_value (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    field_id     INTEGER NOT NULL REFERENCES field(id) ON DELETE CASCADE,
    site_id      INTEGER REFERENCES site(id),
    attendant_id INTEGER REFERENCES attendant(id),
    day          TEXT,
    value        TEXT NOT NULL,
    loading_id   INTEGER REFERENCES loading(id) ON DELETE CASCADE,
    document_id  INTEGER REFERENCES document(id) ON DELETE SET NULL,
    place        TEXT NOT NULL
) STRICT;
CREATE INDEX field_value_field ON field_value(field_id);
CREATE INDEX field_value_site ON field_value(site_id);
CREATE INDEX field_value_attendant ON field_value(attendant_id);
CREATE INDEX field_value_loading ON field_value(loading_id);
CREATE INDEX field_value_document ON field_value(document_id);
