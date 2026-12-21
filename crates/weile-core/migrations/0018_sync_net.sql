-- Sync Etappe 3a (Netzkern). Aufgaben 4, 5 und 6 ergänzen diese Migration.
--
-- Aufgabe 3: Mengen (Regel 4.10 ohne Termine) und Anhang-Metadaten (4.8) im Protokoll.
-- `reminders_sent`, `mail_imports` und `attachments` bekommen `uid`, `origin_device` und `hlc`.
-- Ihre Datensätze sind unveränderlich (`rev` immer 1) und stehen vollständig in
-- `sync_set_records`; die Tabellen selbst zeigen je Schlüssel nur den Datensatz mit kleinstem
-- `(hlc, origin_device, uid)`. Die übrigen Datensätze desselben Schlüssels bleiben für
-- Weiterleitung und Prüfwerte erhalten.
--
-- Bestand wie in 0016: `uid` als zufällige Hex-Kennung, `origin_device = ''`, `hlc` aus der
-- Zeitspalte `<< 16`; die Protokolleinträge des leeren Geräts ordnet `Store::with_device` zu.

-- SQLite kann eine CHECK-Klausel nicht ändern: `sync_changes` wird neu aufgebaut wie in 0017.
CREATE TABLE sync_changes_new (
  origin_device TEXT NOT NULL,
  seq           INTEGER NOT NULL,
  kind          TEXT NOT NULL CHECK (kind IN ('block','structure','document','person','deletion',
                  'calendar','event_note','mail_import','reminder','attachment')),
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

ALTER TABLE reminders_sent ADD COLUMN uid TEXT;
ALTER TABLE reminders_sent ADD COLUMN origin_device TEXT NOT NULL DEFAULT '';
ALTER TABLE reminders_sent ADD COLUMN hlc INTEGER NOT NULL DEFAULT 0;
UPDATE reminders_sent SET uid = lower(hex(randomblob(16))), hlc = sent_at << 16;
CREATE UNIQUE INDEX idx_reminders_sent_uid ON reminders_sent(uid);

-- `mail_imports.document_id` ohne Fremdschlüssel: Der Import bleibt auch nach dem endgültigen
-- Löschen der Notiz stehen und darf auf eine Notiz zeigen, die noch nicht angekommen ist.
CREATE TABLE mail_imports_new (
  message_key   TEXT PRIMARY KEY,
  document_id   TEXT,
  imported_at   INTEGER NOT NULL,
  uid           TEXT UNIQUE,
  origin_device TEXT NOT NULL DEFAULT '',
  hlc           INTEGER NOT NULL DEFAULT 0
);
INSERT INTO mail_imports_new (message_key, document_id, imported_at, uid, hlc)
SELECT message_key, document_id, imported_at, lower(hex(randomblob(16))), imported_at << 16
FROM mail_imports;
DROP TABLE mail_imports;
ALTER TABLE mail_imports_new RENAME TO mail_imports;

ALTER TABLE attachments ADD COLUMN uid TEXT;
ALTER TABLE attachments ADD COLUMN origin_device TEXT NOT NULL DEFAULT '';
ALTER TABLE attachments ADD COLUMN hlc INTEGER NOT NULL DEFAULT 0;
UPDATE attachments SET uid = lower(hex(randomblob(16))), hlc = created_at << 16;
CREATE UNIQUE INDEX idx_attachments_uid ON attachments(uid);

-- Alle Datensätze der Mengen. `key` ist der Objektschlüssel des Prüfwerts
-- (`rem:<document_id>:<block_id>:<due_at>`, `mail:<message_key>`, `att:<hash>`), `record` der
-- Datensatz als JSON wie im Paket.
CREATE TABLE sync_set_records (
  uid           TEXT PRIMARY KEY,
  kind          TEXT NOT NULL CHECK (kind IN ('mail_import','reminder','attachment')),
  key           TEXT NOT NULL,
  record        TEXT NOT NULL,
  origin_device TEXT NOT NULL,
  hlc           INTEGER NOT NULL
);
CREATE INDEX idx_sync_set_records_key ON sync_set_records(key, hlc, origin_device, uid);

INSERT INTO sync_set_records (uid, kind, key, record, origin_device, hlc)
SELECT uid, 'reminder', 'rem:' || document_id || ':' || block_id || ':' || due_at,
       json_object('document_id', document_id, 'block_id', block_id, 'due_at', due_at,
                   'sent_at', sent_at),
       origin_device, hlc
FROM reminders_sent;
INSERT INTO sync_set_records (uid, kind, key, record, origin_device, hlc)
SELECT uid, 'mail_import', 'mail:' || message_key,
       json_object('message_key', message_key, 'document_id', document_id,
                   'imported_at', imported_at),
       origin_device, hlc
FROM mail_imports;
INSERT INTO sync_set_records (uid, kind, key, record, origin_device, hlc)
SELECT uid, 'attachment', 'att:' || hash,
       json_object('hash', hash, 'name', name, 'mime', mime, 'ext', ext, 'size', size,
                   'created_at', created_at),
       origin_device, hlc
FROM attachments;

-- Protokolleinträge des leeren Geräts hinter dessen bisherige `seq`.
INSERT INTO sync_changes (origin_device, seq, kind, uid, rev, hlc)
SELECT '', COALESCE((SELECT MAX(v) FROM (
            SELECT last_seq AS v FROM sync_seq WHERE origin_device = ''
            UNION ALL SELECT MAX(seq) FROM sync_changes WHERE origin_device = '')), 0)
         + ROW_NUMBER() OVER (ORDER BY hlc, kind, uid),
       kind, uid, 1, hlc
FROM sync_set_records;
INSERT INTO sync_seq (origin_device, last_seq)
SELECT '', MAX(seq) FROM sync_changes WHERE origin_device = '' HAVING COUNT(*) > 0
ON CONFLICT(origin_device) DO UPDATE SET last_seq = MAX(last_seq, excluded.last_seq);
