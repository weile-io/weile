-- Sync Etappe 2 (Zusammenführen): Protokollart `deletion`, Löschdatensätze, Haltemarken und
-- abgeleitete Konflikte.
--
-- SQLite kann eine CHECK-Klausel nicht ändern: `sync_changes` wird neu aufgebaut (kopieren,
-- alte Tabelle löschen, umbenennen, Indexe neu). Inhalt und Spalten bleiben unverändert.

CREATE TABLE sync_changes_new (
  origin_device TEXT NOT NULL,
  seq           INTEGER NOT NULL,
  kind          TEXT NOT NULL CHECK (kind IN ('block','structure','document','person','deletion')),
  uid           TEXT NOT NULL UNIQUE,
  rev           INTEGER NOT NULL,
  hlc           INTEGER NOT NULL,
  PRIMARY KEY (origin_device, seq)
);
INSERT INTO sync_changes_new (origin_device, seq, kind, uid, rev, hlc)
SELECT origin_device, seq, kind, uid, rev, hlc FROM sync_changes;
DROP TABLE sync_changes;
ALTER TABLE sync_changes_new RENAME TO sync_changes;
CREATE INDEX idx_sync_changes_hlc ON sync_changes(hlc);

-- Bekannter Stand (Versionsvektor) bei Papierkorb-Versionen; sonst NULL.
ALTER TABLE document_versions ADD COLUMN known TEXT;
ALTER TABLE person_versions ADD COLUMN known TEXT;

-- Löschungen: Grabsteine (`parent_uid` NULL) und Antworten darauf (`decision`).
CREATE TABLE sync_deletions (
  uid           TEXT PRIMARY KEY,
  target_kind   TEXT NOT NULL CHECK (target_kind IN ('document','person')),
  target_id     TEXT NOT NULL,
  parent_uid    TEXT,     -- NULL: Grabstein; sonst die Löschung, auf die geantwortet wird
  decision      TEXT CHECK (decision IN ('purge','keep')),
  known         TEXT NOT NULL,
  origin_device TEXT NOT NULL,
  hlc           INTEGER NOT NULL,
  at            INTEGER NOT NULL,
  CHECK ((parent_uid IS NULL) = (decision IS NULL))
);
CREATE INDEX idx_sync_deletions_target ON sync_deletions(target_kind, target_id);

-- Dokumente, die während des Abgleichs offen gehalten werden (leere neue Notiz, Regel 4.9).
CREATE TABLE sync_held (document_id TEXT PRIMARY KEY);

-- Abgeleitete Konflikte; jedes Gerät berechnet sie aus denselben Versionen.
CREATE TABLE sync_conflicts (
  object_kind TEXT NOT NULL CHECK (object_kind IN ('block','document','person')),
  object_id   TEXT NOT NULL,   -- Dokument- bzw. Personen-ID
  target      TEXT NOT NULL,   -- block: block_id; document: 'title'; person: Feldname
  kind        TEXT NOT NULL CHECK (kind IN ('edit','deleted')),
  winner_uid  TEXT NOT NULL,
  other_uids  TEXT NOT NULL,   -- JSON-Array, sortiert
  PRIMARY KEY (object_kind, object_id, target)
);
