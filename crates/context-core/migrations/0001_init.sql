-- context: initiales Schema. Zeitpunkte = Unix-Millisekunden UTC.

-- Aktueller Stand -------------------------------------------------------------

CREATE TABLE documents (
  id          TEXT PRIMARY KEY,            -- UUIDv7
  title       TEXT NOT NULL DEFAULT '',
  anchor_at   INTEGER NOT NULL,
  anchor_tz   TEXT NOT NULL,
  snippet     TEXT NOT NULL DEFAULT '',    -- abgeleitet: Textanfang für die Timeline
  created_at  INTEGER NOT NULL,
  updated_at  INTEGER NOT NULL,
  deleted_at  INTEGER
);
CREATE INDEX idx_documents_anchor ON documents(anchor_at) WHERE deleted_at IS NULL;

CREATE TABLE blocks (
  document_id TEXT NOT NULL REFERENCES documents(id),
  block_id    TEXT NOT NULL,
  type        TEXT NOT NULL,
  props       TEXT NOT NULL,               -- JSON, kanonisch
  content     TEXT,                        -- JSON, kanonisch; NULL wenn ohne Inhalt
  updated_at  INTEGER NOT NULL,
  PRIMARY KEY (document_id, block_id)
);

CREATE TABLE document_structure (
  document_id TEXT PRIMARY KEY REFERENCES documents(id),
  structure   TEXT NOT NULL,               -- JSON: [{"id": "...", "children": [...]}, ...]
  updated_at  INTEGER NOT NULL
);

-- Historie --------------------------------------------------------------------

CREATE TABLE block_versions (
  version_id  INTEGER PRIMARY KEY,
  document_id TEXT NOT NULL,
  block_id    TEXT NOT NULL,
  op          TEXT NOT NULL CHECK (op IN ('create', 'update', 'delete')),
  type        TEXT,
  props       TEXT,
  content     TEXT,
  valid_from  INTEGER NOT NULL,
  last_edit   INTEGER NOT NULL
);
CREATE INDEX idx_bv_block ON block_versions(document_id, block_id, valid_from);
CREATE INDEX idx_bv_time  ON block_versions(valid_from);

CREATE TABLE structure_versions (
  version_id  INTEGER PRIMARY KEY,
  document_id TEXT NOT NULL,
  structure   TEXT NOT NULL,
  valid_from  INTEGER NOT NULL,
  last_edit   INTEGER NOT NULL
);
CREATE INDEX idx_sv_doc ON structure_versions(document_id, valid_from);

CREATE TABLE document_versions (
  version_id  INTEGER PRIMARY KEY,
  document_id TEXT NOT NULL,
  title       TEXT NOT NULL,
  anchor_at   INTEGER NOT NULL,
  anchor_tz   TEXT NOT NULL,
  deleted_at  INTEGER,
  valid_from  INTEGER NOT NULL,
  last_edit   INTEGER NOT NULL
);
CREATE INDEX idx_dv_doc ON document_versions(document_id, valid_from);

-- Abgeleitete Daten -------------------------------------------------------------

CREATE TABLE links (
  source_document_id TEXT NOT NULL,
  source_block_id    TEXT NOT NULL,
  target_document_id TEXT NOT NULL,
  PRIMARY KEY (source_document_id, source_block_id, target_document_id)
);
CREATE INDEX idx_links_target ON links(target_document_id);

CREATE TABLE tags (
  document_id TEXT NOT NULL,
  block_id    TEXT NOT NULL,
  tag         TEXT NOT NULL,               -- normalisiert (klein, ohne '#')
  PRIMARY KEY (document_id, block_id, tag)
);
CREATE INDEX idx_tags_tag ON tags(tag);

-- block_id '' = Titel des Dokuments
CREATE VIRTUAL TABLE blocks_fts USING fts5(
  document_id UNINDEXED, block_id UNINDEXED, text,
  tokenize = 'unicode61 remove_diacritics 2'
);

CREATE TABLE settings (
  key   TEXT PRIMARY KEY,
  value TEXT NOT NULL                       -- JSON
);
