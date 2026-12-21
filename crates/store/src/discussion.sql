-- Created by the first explicit discussion write, never by preview.
CREATE TABLE review_inputs (
  digest TEXT PRIMARY KEY,
  base BLOB NOT NULL REFERENCES revisions,
  origin TEXT NOT NULL,
  overlay TEXT NOT NULL,
  changes INTEGER NOT NULL CHECK(changes >= 0)
) STRICT;

CREATE TABLE review_threads (
  id BLOB PRIMARY KEY,
  digest TEXT NOT NULL REFERENCES review_inputs,
  sequence TEXT NOT NULL,
  subject TEXT NOT NULL,
  version INTEGER NOT NULL CHECK(version > 0),
  resolved INTEGER NOT NULL CHECK(resolved IN (0,1)),
  updated INTEGER NOT NULL
) STRICT;

-- A monotonic event ID orders two changes within the same millisecond.
CREATE TABLE review_messages (
  number INTEGER PRIMARY KEY,
  thread BLOB NOT NULL REFERENCES review_threads,
  version INTEGER NOT NULL CHECK(version > 0),
  actor TEXT NOT NULL CHECK(actor IN ('human', 'agent')),
  created_ms INTEGER NOT NULL,
  action TEXT NOT NULL CHECK(action IN ('comment', 'reply', 'resolve', 'reopen')),
  body TEXT NOT NULL,
  UNIQUE(thread, version)
) STRICT;
CREATE INDEX review_recent ON review_threads(updated DESC);
CREATE INDEX review_sequence ON review_threads(sequence,updated DESC);
CREATE INDEX review_open ON review_threads(resolved,updated DESC);
