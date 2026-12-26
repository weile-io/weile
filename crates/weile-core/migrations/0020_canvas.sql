-- Canvas: dritte Art von Dokument neben Notiz und Thema. Karten und Pfeile sind gewöhnliche Blöcke
-- (`canvasCard`, `canvasEdge`), deshalb ändert sich sonst nichts.
--
-- SQLite kann eine CHECK-Klausel nicht ändern. `documents` wird aber nicht neu aufgebaut wie
-- `sync_changes`: Andere Tabellen verweisen darauf. Stattdessen wird nur die Spalte ausgetauscht.
-- `document_versions.kind` hat keine solche Klausel.
DROP INDEX idx_documents_topics;
ALTER TABLE documents ADD COLUMN kind_new TEXT NOT NULL DEFAULT 'note' CHECK (kind_new IN ('note', 'topic', 'canvas'));
UPDATE documents SET kind_new = kind WHERE kind <> 'note';
ALTER TABLE documents DROP COLUMN kind;
ALTER TABLE documents RENAME COLUMN kind_new TO kind;
CREATE INDEX idx_documents_topics ON documents(updated_at) WHERE deleted_at IS NULL AND kind = 'topic';
