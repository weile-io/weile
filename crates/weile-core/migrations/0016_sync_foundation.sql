-- Sync-Fundament: Jede Version bekommt eine globale Kennung, Gerät, HLC-Zeitstempel, Revision
-- und Basis; jede Änderung steht zusätzlich im Änderungsprotokoll `sync_changes` (pro Gerät, mit
-- fortlaufender `seq`).
--
-- Bestandsversionen gehören keinem Gerät (`origin_device = ''`). Ihre `uid` ist nur eindeutig,
-- keine UUID. Der HLC ist `last_edit << 16` (Zähler 0). Als Basis gilt die vorige Version
-- desselben Objekts (Block, Dokumentstruktur, Dokument, Person), Revision 1.
-- Rückgefüllte Versionen können denselben HLC haben (gleiches `last_edit`); `seq` bricht den
-- Gleichstand über `version_id`, später gilt `seq` als letzte Instanz. So bekommt ein Nachfolger
-- nie eine kleinere `seq` als seine Basis.
-- Die Rückfüllung läuft je Tabelle in einem Durchgang; die Indexe entstehen erst danach.

ALTER TABLE block_versions ADD COLUMN uid TEXT;
ALTER TABLE block_versions ADD COLUMN origin_device TEXT NOT NULL DEFAULT '';
ALTER TABLE block_versions ADD COLUMN hlc INTEGER NOT NULL DEFAULT 0;
ALTER TABLE block_versions ADD COLUMN rev INTEGER NOT NULL DEFAULT 1;
ALTER TABLE block_versions ADD COLUMN bases TEXT NOT NULL DEFAULT '[]';
UPDATE block_versions SET uid = lower(hex(randomblob(16))), hlc = last_edit << 16;
UPDATE block_versions SET bases = json_array(json_array(c.prev, 1))
  FROM (SELECT version_id, LAG(uid) OVER (PARTITION BY document_id, block_id ORDER BY version_id) AS prev
        FROM block_versions) AS c
  WHERE block_versions.version_id = c.version_id AND c.prev IS NOT NULL;

ALTER TABLE structure_versions ADD COLUMN uid TEXT;
ALTER TABLE structure_versions ADD COLUMN origin_device TEXT NOT NULL DEFAULT '';
ALTER TABLE structure_versions ADD COLUMN hlc INTEGER NOT NULL DEFAULT 0;
ALTER TABLE structure_versions ADD COLUMN rev INTEGER NOT NULL DEFAULT 1;
ALTER TABLE structure_versions ADD COLUMN bases TEXT NOT NULL DEFAULT '[]';
UPDATE structure_versions SET uid = lower(hex(randomblob(16))), hlc = last_edit << 16;
UPDATE structure_versions SET bases = json_array(json_array(c.prev, 1))
  FROM (SELECT version_id, LAG(uid) OVER (PARTITION BY document_id ORDER BY version_id) AS prev
        FROM structure_versions) AS c
  WHERE structure_versions.version_id = c.version_id AND c.prev IS NOT NULL;

ALTER TABLE document_versions ADD COLUMN uid TEXT;
ALTER TABLE document_versions ADD COLUMN origin_device TEXT NOT NULL DEFAULT '';
ALTER TABLE document_versions ADD COLUMN hlc INTEGER NOT NULL DEFAULT 0;
ALTER TABLE document_versions ADD COLUMN rev INTEGER NOT NULL DEFAULT 1;
ALTER TABLE document_versions ADD COLUMN bases TEXT NOT NULL DEFAULT '[]';
UPDATE document_versions SET uid = lower(hex(randomblob(16))), hlc = last_edit << 16;
UPDATE document_versions SET bases = json_array(json_array(c.prev, 1))
  FROM (SELECT version_id, LAG(uid) OVER (PARTITION BY document_id ORDER BY version_id) AS prev
        FROM document_versions) AS c
  WHERE document_versions.version_id = c.version_id AND c.prev IS NOT NULL;

ALTER TABLE person_versions ADD COLUMN uid TEXT;
ALTER TABLE person_versions ADD COLUMN origin_device TEXT NOT NULL DEFAULT '';
ALTER TABLE person_versions ADD COLUMN hlc INTEGER NOT NULL DEFAULT 0;
ALTER TABLE person_versions ADD COLUMN rev INTEGER NOT NULL DEFAULT 1;
ALTER TABLE person_versions ADD COLUMN bases TEXT NOT NULL DEFAULT '[]';
UPDATE person_versions SET uid = lower(hex(randomblob(16))), hlc = last_edit << 16;
UPDATE person_versions SET bases = json_array(json_array(c.prev, 1))
  FROM (SELECT version_id, LAG(uid) OVER (PARTITION BY person_id ORDER BY version_id) AS prev
        FROM person_versions) AS c
  WHERE person_versions.version_id = c.version_id AND c.prev IS NOT NULL;

CREATE TABLE sync_changes (
  origin_device TEXT NOT NULL,
  seq           INTEGER NOT NULL,
  kind          TEXT NOT NULL CHECK (kind IN ('block','structure','document','person')),
  uid           TEXT NOT NULL UNIQUE,
  rev           INTEGER NOT NULL,
  hlc           INTEGER NOT NULL,
  PRIMARY KEY (origin_device, seq)
);

INSERT INTO sync_changes (origin_device, seq, kind, uid, rev, hlc)
SELECT '', ROW_NUMBER() OVER (ORDER BY hlc, kind, version_id), kind, uid, rev, hlc
FROM (
  SELECT 'block' AS kind, version_id, uid, rev, hlc FROM block_versions
  UNION ALL
  SELECT 'structure' AS kind, version_id, uid, rev, hlc FROM structure_versions
  UNION ALL
  SELECT 'document' AS kind, version_id, uid, rev, hlc FROM document_versions
  UNION ALL
  SELECT 'person' AS kind, version_id, uid, rev, hlc FROM person_versions
);

-- Höchste je vergebene `seq` pro Gerät. Sie sinkt nie, auch wenn Protokolleinträge ersetzt oder
-- später gelöscht werden; sonst bekäme eine neue Revision dieselbe `seq` zurück.
CREATE TABLE sync_seq (
  origin_device TEXT PRIMARY KEY,
  last_seq      INTEGER NOT NULL
);
INSERT INTO sync_seq (origin_device, last_seq)
SELECT '', MAX(seq) FROM sync_changes HAVING COUNT(*) > 0;

CREATE UNIQUE INDEX idx_bv_uid ON block_versions(uid);
CREATE UNIQUE INDEX idx_sv_uid ON structure_versions(uid);
CREATE UNIQUE INDEX idx_dv_uid ON document_versions(uid);
CREATE UNIQUE INDEX idx_pv_uid ON person_versions(uid);
-- Die Uhr startet beim größten HLC des Protokolls (`Stamper::load`); der Index macht das billig.
CREATE INDEX idx_sync_changes_hlc ON sync_changes(hlc);
