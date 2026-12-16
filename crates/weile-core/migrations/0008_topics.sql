-- Themen (16.12.2026): Dokumente ohne Zeitpunkt, z. B. allgemeine Notizen zu einem Projekt. Sie
-- erscheinen nicht in der Timeline, behalten aber Ankerzeit und Zeitzone (beim Zurückwandeln in eine
-- Notiz gelten sie wieder). Alle bisherigen Dokumente sind Notizen.
ALTER TABLE documents ADD COLUMN kind TEXT NOT NULL DEFAULT 'note' CHECK (kind IN ('note', 'topic'));
ALTER TABLE document_versions ADD COLUMN kind TEXT NOT NULL DEFAULT 'note';
CREATE INDEX idx_documents_topics ON documents(updated_at) WHERE deleted_at IS NULL AND kind = 'topic';
