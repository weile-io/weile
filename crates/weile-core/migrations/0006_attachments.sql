-- Anhänge (F23): Dateien liegen unveränderlich unter attachments/<2 Zeichen>/<sha256>.<endung>,
-- hier nur die Metadaten. Blöcke verweisen über `url = "attachment:<sha256>"` darauf.
CREATE TABLE attachments (
  hash        TEXT PRIMARY KEY,            -- SHA-256 des Inhalts, hex
  name        TEXT NOT NULL,               -- ursprünglicher Dateiname (beim ersten Import)
  mime        TEXT NOT NULL,
  ext         TEXT NOT NULL,               -- Endung der Datei im Ordner (für „Öffnen mit …“)
  size        INTEGER NOT NULL,
  created_at  INTEGER NOT NULL
);
