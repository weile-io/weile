-- Herkunft von Änderungen durch KI-Agenten (17.12.2026): angelegte Dokumente und Personen sind
-- markiert, Dokumente tragen den Zeitpunkt der letzten Änderung durch einen Agenten, und Fassungen
-- in der Historie, die ein Agent geschrieben hat, ebenso. Agenten-Fassungen werden nie mit
-- Bearbeitungen des Nutzers zusammengefasst.
ALTER TABLE documents ADD COLUMN agent_created INTEGER NOT NULL DEFAULT 0;
ALTER TABLE documents ADD COLUMN agent_changed_at INTEGER;
ALTER TABLE people ADD COLUMN agent_created INTEGER NOT NULL DEFAULT 0;
ALTER TABLE block_versions ADD COLUMN by_agent INTEGER NOT NULL DEFAULT 0;
ALTER TABLE structure_versions ADD COLUMN by_agent INTEGER NOT NULL DEFAULT 0;
