-- Aufgaben: aus Checklisten-Blöcken (`checkListItem`) abgeleitet, wie `links` und `tags`.
-- Quelle der Wahrheit bleibt der Block; diese Tabelle wird bei jedem Speichern neu geschrieben.
CREATE TABLE tasks (
  document_id TEXT NOT NULL,
  block_id    TEXT NOT NULL,
  checked     INTEGER NOT NULL,            -- 0/1, aus props.checked
  text        TEXT NOT NULL,               -- Klartext des Blocks (ohne Kinder)
  checked_at  INTEGER,                     -- ms UTC, seit wann abgehakt; NULL wenn offen
  PRIMARY KEY (document_id, block_id)
);
CREATE INDEX idx_tasks_checked ON tasks(checked, checked_at);

-- Bestehende Checklisten übernehmen. Text aus dem Suchindex; als Zeitpunkt des Abhakens dient
-- mangels besserer Angabe die letzte Änderung des Blocks.
INSERT INTO tasks (document_id, block_id, checked, text, checked_at)
SELECT b.document_id,
       b.block_id,
       coalesce(json_extract(b.props, '$.checked'), 0) = 1,
       coalesce((SELECT f.text FROM blocks_fts f WHERE f.document_id = b.document_id AND f.block_id = b.block_id), ''),
       CASE WHEN coalesce(json_extract(b.props, '$.checked'), 0) = 1 THEN b.updated_at END
FROM blocks b
WHERE b.type = 'checkListItem';
