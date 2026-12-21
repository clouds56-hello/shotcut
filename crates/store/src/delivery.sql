-- A project can acquire this extension on its first tracked export.
-- Incomplete rows never enter ordinary history or become render sources.
CREATE TABLE IF NOT EXISTS deliveries (
  id BLOB PRIMARY KEY,
  base BLOB NOT NULL REFERENCES revisions,
  summary TEXT NOT NULL,
  origin TEXT NOT NULL,
  overlay TEXT NOT NULL,
  complete INTEGER NOT NULL CHECK(complete IN (0,1))
) STRICT;
