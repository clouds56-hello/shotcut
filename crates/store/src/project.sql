CREATE TABLE project (
  single INTEGER PRIMARY KEY CHECK(single = 1),
  id BLOB NOT NULL
) STRICT;

CREATE TABLE revisions (
  id BLOB PRIMARY KEY,
  parent BLOB REFERENCES revisions,
  created_ms INTEGER NOT NULL,
  actor TEXT NOT NULL CHECK(actor IN ('human', 'agent')),
  message TEXT NOT NULL,
  body TEXT NOT NULL
) STRICT;

CREATE TABLE branches (
  name TEXT PRIMARY KEY,
  head BLOB NOT NULL REFERENCES revisions
) STRICT;

CREATE TABLE checkpoints (
  name TEXT PRIMARY KEY,
  head BLOB NOT NULL REFERENCES revisions
) STRICT;
