-- Version 2: imports sit in layers. A newer import covers older ones for the
-- sites and days it speaks for, and taking it back uncovers them again.
ALTER TABLE batch ADD COLUMN profile TEXT NOT NULL DEFAULT '';
ALTER TABLE batch ADD COLUMN profile_json TEXT NOT NULL DEFAULT '';
-- What the checks found, as JSON.
ALTER TABLE batch ADD COLUMN report TEXT NOT NULL DEFAULT '';
-- 1 if older figures that are missing from this import stay in view.
ALTER TABLE batch ADD COLUMN keeps_missing INTEGER NOT NULL DEFAULT 0;

-- same_as is the link the user made. person_id is worked out from it.
ALTER TABLE attendant ADD COLUMN same_as INTEGER REFERENCES attendant(id) ON DELETE SET NULL;
ALTER TABLE attendant ADD COLUMN person_id INTEGER;
CREATE INDEX attendant_same_as ON attendant(same_as);
UPDATE attendant SET person_id = id;

-- Pairs the user said are different people, so the app asks only once.
CREATE TABLE not_same (
    a INTEGER NOT NULL REFERENCES attendant(id) ON DELETE CASCADE,
    b INTEGER NOT NULL REFERENCES attendant(id) ON DELETE CASCADE,
    PRIMARY KEY (a, b)
) STRICT, WITHOUT ROWID;
CREATE INDEX not_same_b ON not_same(b);

CREATE TABLE profile (
    name TEXT PRIMARY KEY,
    json TEXT NOT NULL
) STRICT, WITHOUT ROWID;

CREATE TABLE covered (
    site_id  INTEGER NOT NULL REFERENCES site(id) ON DELETE CASCADE,
    day      TEXT NOT NULL,
    batch_id INTEGER NOT NULL REFERENCES batch(id) ON DELETE CASCADE,
    PRIMARY KEY (site_id, day, batch_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX covered_batch ON covered(batch_id);

-- The old tables allowed one figure per day in total. Now it is one per day
-- in each import, and the same file can be read again with a better profile.
CREATE TABLE source_file2 (
    id       INTEGER PRIMARY KEY,
    batch_id INTEGER NOT NULL REFERENCES batch(id) ON DELETE CASCADE,
    name     TEXT NOT NULL,
    sha256   BLOB NOT NULL CHECK (length(sha256) = 32),
    content  BLOB NOT NULL,
    UNIQUE (batch_id, sha256)
) STRICT;
INSERT INTO source_file2 SELECT id, batch_id, name, sha256, content FROM source_file;

CREATE TABLE entry2 (
    id           INTEGER PRIMARY KEY,
    batch_id     INTEGER NOT NULL REFERENCES batch(id) ON DELETE CASCADE,
    attendant_id INTEGER NOT NULL REFERENCES attendant(id),
    day          TEXT NOT NULL,
    cents        INTEGER NOT NULL,
    file_id      INTEGER NOT NULL REFERENCES source_file2(id) ON DELETE CASCADE,
    tab          TEXT NOT NULL,
    cell         TEXT NOT NULL,
    live         INTEGER NOT NULL DEFAULT 1,
    UNIQUE (attendant_id, day, batch_id)
) STRICT;
INSERT INTO entry2 SELECT id, batch_id, attendant_id, day, cents, file_id, tab, cell, 1 FROM entry;

CREATE TABLE site_day2 (
    id         INTEGER PRIMARY KEY,
    batch_id   INTEGER NOT NULL REFERENCES batch(id) ON DELETE CASCADE,
    site_id    INTEGER NOT NULL REFERENCES site(id),
    day        TEXT NOT NULL,
    cash_cents INTEGER NOT NULL,
    card_cents INTEGER NOT NULL,
    file_id    INTEGER NOT NULL REFERENCES source_file2(id) ON DELETE CASCADE,
    tab        TEXT NOT NULL,
    cell       TEXT NOT NULL,
    card_cells TEXT NOT NULL,
    live       INTEGER NOT NULL DEFAULT 1,
    UNIQUE (site_id, day, batch_id)
) STRICT;
INSERT INTO site_day2
    SELECT id, batch_id, site_id, day, cash_cents, card_cents, file_id, tab, cell, '', 1 FROM site_day;

CREATE TABLE comment2 (
    id           INTEGER PRIMARY KEY,
    batch_id     INTEGER NOT NULL REFERENCES batch(id) ON DELETE CASCADE,
    site_id      INTEGER NOT NULL REFERENCES site(id),
    attendant_id INTEGER REFERENCES attendant(id),
    day          TEXT NOT NULL,
    kind         TEXT NOT NULL CHECK (kind IN ('note', 'threaded')),
    author       TEXT NOT NULL,
    body         TEXT NOT NULL,
    file_id      INTEGER NOT NULL REFERENCES source_file2(id) ON DELETE CASCADE,
    tab          TEXT NOT NULL,
    cell         TEXT NOT NULL,
    live         INTEGER NOT NULL DEFAULT 1
) STRICT;
INSERT INTO comment2
    SELECT id, batch_id, site_id, attendant_id, day, kind, author, body, file_id, tab, cell, 1 FROM comment;

INSERT INTO covered (site_id, day, batch_id)
    SELECT a.site_id, e.day, e.batch_id FROM entry e JOIN attendant a ON a.id = e.attendant_id
    UNION SELECT site_id, day, batch_id FROM site_day
    UNION SELECT site_id, day, batch_id FROM comment;

-- Children first, so dropping the originals cannot cascade into anything.
DROP TABLE comment;
DROP TABLE site_day;
DROP TABLE entry;
DROP TABLE source_file;
ALTER TABLE source_file2 RENAME TO source_file;
ALTER TABLE entry2 RENAME TO entry;
ALTER TABLE site_day2 RENAME TO site_day;
ALTER TABLE comment2 RENAME TO comment;

CREATE INDEX entry_batch ON entry(batch_id);
CREATE INDEX entry_file ON entry(file_id);
CREATE INDEX site_day_batch ON site_day(batch_id);
CREATE INDEX site_day_file ON site_day(file_id);
CREATE INDEX comment_batch ON comment(batch_id);
CREATE INDEX comment_file ON comment(file_id);
CREATE INDEX comment_attendant ON comment(attendant_id);
CREATE INDEX comment_site ON comment(site_id);
