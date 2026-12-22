-- Version 1. Never edit a released version: add a new numbered step instead.
CREATE TABLE setting (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
) STRICT, WITHOUT ROWID;

-- One row per import. Deleting it takes back everything it brought in.
CREATE TABLE batch (
    id         INTEGER PRIMARY KEY,
    kind       TEXT NOT NULL CHECK (kind IN ('sample', 'import')),
    created_at TEXT NOT NULL
) STRICT;

-- Originals, byte for byte, with their SHA-256.
CREATE TABLE source_file (
    id       INTEGER PRIMARY KEY,
    batch_id INTEGER NOT NULL REFERENCES batch(id) ON DELETE CASCADE,
    name     TEXT NOT NULL,
    sha256   BLOB NOT NULL UNIQUE CHECK (length(sha256) = 32),
    content  BLOB NOT NULL
) STRICT;
CREATE INDEX source_file_batch ON source_file(batch_id);

CREATE TABLE site (
    id   INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    key  TEXT NOT NULL UNIQUE
) STRICT;

-- The same name at two sites is two separate people.
CREATE TABLE attendant (
    id      INTEGER PRIMARY KEY,
    site_id INTEGER NOT NULL REFERENCES site(id) ON DELETE CASCADE,
    name    TEXT NOT NULL,
    key     TEXT NOT NULL,
    UNIQUE (site_id, key)
) STRICT;

-- Money is whole cents. Positive is over, negative is short.
CREATE TABLE entry (
    id           INTEGER PRIMARY KEY,
    batch_id     INTEGER NOT NULL REFERENCES batch(id) ON DELETE CASCADE,
    attendant_id INTEGER NOT NULL REFERENCES attendant(id),
    day          TEXT NOT NULL,
    cents        INTEGER NOT NULL,
    file_id      INTEGER NOT NULL REFERENCES source_file(id) ON DELETE CASCADE,
    tab          TEXT NOT NULL,
    cell         TEXT NOT NULL,
    UNIQUE (attendant_id, day)
) STRICT;
CREATE INDEX entry_batch ON entry(batch_id);
CREATE INDEX entry_file ON entry(file_id);

CREATE TABLE site_day (
    id         INTEGER PRIMARY KEY,
    batch_id   INTEGER NOT NULL REFERENCES batch(id) ON DELETE CASCADE,
    site_id    INTEGER NOT NULL REFERENCES site(id),
    day        TEXT NOT NULL,
    cash_cents INTEGER NOT NULL,
    card_cents INTEGER NOT NULL,
    file_id    INTEGER NOT NULL REFERENCES source_file(id) ON DELETE CASCADE,
    tab        TEXT NOT NULL,
    cell       TEXT NOT NULL,
    UNIQUE (site_id, day)
) STRICT;
CREATE INDEX site_day_batch ON site_day(batch_id);
CREATE INDEX site_day_file ON site_day(file_id);

CREATE TABLE comment (
    id           INTEGER PRIMARY KEY,
    batch_id     INTEGER NOT NULL REFERENCES batch(id) ON DELETE CASCADE,
    site_id      INTEGER NOT NULL REFERENCES site(id),
    attendant_id INTEGER REFERENCES attendant(id),
    day          TEXT NOT NULL,
    kind         TEXT NOT NULL CHECK (kind IN ('note', 'threaded')),
    author       TEXT NOT NULL,
    body         TEXT NOT NULL,
    file_id      INTEGER NOT NULL REFERENCES source_file(id) ON DELETE CASCADE,
    tab          TEXT NOT NULL,
    cell         TEXT NOT NULL
) STRICT;
CREATE INDEX comment_batch ON comment(batch_id);
CREATE INDEX comment_file ON comment(file_id);
CREATE INDEX comment_attendant ON comment(attendant_id);
