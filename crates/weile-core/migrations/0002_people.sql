-- Personen: Kontaktdaten mit Firma/Abteilung, Historie und Erwähnungen in Dokumenten.

CREATE TABLE people (
  id            TEXT PRIMARY KEY,          -- UUIDv7
  data          TEXT NOT NULL,             -- JSON (PersonData), kanonisch
  -- abgeleitet aus `data`, für Abfragen und Sortierung:
  display_name  TEXT NOT NULL,
  sort_key      TEXT NOT NULL,             -- klein: Nachname, Vorname, Anzeigename
  company       TEXT NOT NULL DEFAULT '',
  department    TEXT NOT NULL DEFAULT '',
  search_text   TEXT NOT NULL DEFAULT '',  -- klein: Name, Firma, Abteilung, Position, E-Mail, Telefon
  created_at    INTEGER NOT NULL,
  updated_at    INTEGER NOT NULL,
  deleted_at    INTEGER                    -- Papierkorb
);
CREATE INDEX idx_people_sort ON people(sort_key) WHERE deleted_at IS NULL;
CREATE INDEX idx_people_company ON people(company) WHERE deleted_at IS NULL;

-- Jede Änderung als vollständiger Stand (wie document_versions), zusammengefasst innerhalb
-- des Coalescing-Fensters. valid_from = Zeitpunkt der Bearbeitung, nicht der fachlichen Gültigkeit.
CREATE TABLE person_versions (
  version_id  INTEGER PRIMARY KEY,
  person_id   TEXT NOT NULL,
  data        TEXT NOT NULL,
  deleted_at  INTEGER,
  valid_from  INTEGER NOT NULL,
  last_edit   INTEGER NOT NULL
);
CREATE INDEX idx_pv_person ON person_versions(person_id, valid_from);

-- Abgeleitet aus `personMention`-Inline-Elementen (wie links/tags pro Block).
CREATE TABLE mentions (
  document_id TEXT NOT NULL,
  block_id    TEXT NOT NULL,
  person_id   TEXT NOT NULL,
  PRIMARY KEY (document_id, block_id, person_id)
);
CREATE INDEX idx_mentions_person ON mentions(person_id);
