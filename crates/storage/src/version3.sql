-- Version 3: views the user saved by name.
CREATE TABLE saved_view (
    name TEXT PRIMARY KEY COLLATE NOCASE,
    json TEXT NOT NULL
) STRICT, WITHOUT ROWID;
