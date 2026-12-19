-- Suchindex mit eigener Inhaltstabelle (FTS5 „external content“).
--
-- Vorher war `blocks_fts` eine FTS5-Tabelle mit den Spalten `document_id` und `block_id` als
-- UNINDEXED. `DELETE FROM blocks_fts WHERE document_id = ? AND block_id = ?` – bei jedem
-- gespeicherten Block – musste deshalb die ganze Tabelle lesen (20 000 Notizen: rund 50 ms je
-- geändertem Block, Umbenennen einer verlinkten Notiz Sekunden).
--
-- Jetzt steht der Suchtext in der normalen Tabelle `search_text` (mit Index zum Löschen);
-- `blocks_fts` ist nur noch ihr Volltextindex und wird von Triggern mitgeführt. Geschrieben und
-- gelöscht wird ausschließlich in `search_text`; gesucht weiter mit `blocks_fts MATCH`.

CREATE TABLE search_text (
  id          INTEGER PRIMARY KEY,
  document_id TEXT NOT NULL,
  block_id    TEXT NOT NULL,              -- '' = Titel des Dokuments
  text        TEXT NOT NULL
);
CREATE INDEX idx_search_text_block ON search_text(document_id, block_id);

INSERT INTO search_text (id, document_id, block_id, text)
  SELECT rowid, document_id, block_id, coalesce(text, '') FROM blocks_fts;

DROP TABLE blocks_fts;

CREATE VIRTUAL TABLE blocks_fts USING fts5(
  document_id UNINDEXED, block_id UNINDEXED, text,
  content = 'search_text', content_rowid = 'id',
  tokenize = 'unicode61 remove_diacritics 2'
);
INSERT INTO blocks_fts (blocks_fts) VALUES ('rebuild');

CREATE TRIGGER search_text_ai AFTER INSERT ON search_text BEGIN
  INSERT INTO blocks_fts (rowid, document_id, block_id, text)
    VALUES (new.id, new.document_id, new.block_id, new.text);
END;
CREATE TRIGGER search_text_ad AFTER DELETE ON search_text BEGIN
  INSERT INTO blocks_fts (blocks_fts, rowid, document_id, block_id, text)
    VALUES ('delete', old.id, old.document_id, old.block_id, old.text);
END;
CREATE TRIGGER search_text_au AFTER UPDATE ON search_text BEGIN
  INSERT INTO blocks_fts (blocks_fts, rowid, document_id, block_id, text)
    VALUES ('delete', old.id, old.document_id, old.block_id, old.text);
  INSERT INTO blocks_fts (rowid, document_id, block_id, text)
    VALUES (new.id, new.document_id, new.block_id, new.text);
END;
