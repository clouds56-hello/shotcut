CREATE TABLE steps (
  id INTEGER PRIMARY KEY,
  parent INTEGER REFERENCES steps,
  delta TEXT NOT NULL
) STRICT;

CREATE TABLE work (
  single INTEGER PRIMARY KEY CHECK(single = 1),
  id BLOB NOT NULL,
  project BLOB NOT NULL,
  base BLOB NOT NULL,
  snapshot TEXT NOT NULL,
  token BLOB NOT NULL,
  generation INTEGER NOT NULL DEFAULT 0,
  cursor INTEGER REFERENCES steps
) STRICT;

-- Only changed entries are stored here. NULL represents a deletion.
CREATE TABLE overlay (
  id TEXT PRIMARY KEY,
  body TEXT
) STRICT;

CREATE TABLE redo (
  step INTEGER PRIMARY KEY REFERENCES steps
) STRICT;

CREATE TABLE events (
  generation INTEGER PRIMARY KEY,
  token BLOB NOT NULL UNIQUE,
  base BLOB NOT NULL,
  created_ms INTEGER NOT NULL,
  actor TEXT NOT NULL CHECK(actor IN ('human', 'agent')),
  action TEXT NOT NULL,
  step INTEGER REFERENCES steps,
  changed TEXT NOT NULL
) STRICT;
