-- Linksammlung: Ein gespeicherter Link ist ein gewöhnlicher Block (`bookmark`, `props`: `url`, `title`, `description`).
-- Der Index ist für die Ansicht „Links“, die sie aus allen Dokumenten sammelt.
--
-- Eine ältere Fassung von Weile kennt die Block-Art nicht. Darum ein neues Schema: Zwischen verschiedenen pausiert der Sync.
CREATE INDEX idx_blocks_bookmark ON blocks(document_id, block_id) WHERE type = 'bookmark';
