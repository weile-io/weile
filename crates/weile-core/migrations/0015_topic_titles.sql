-- Titel von Themen in den Suchindex nachtragen. `create_topic` schrieb den Titel eines neu
-- angelegten Themas nicht in `search_text`; über den Titel war es erst nach einem Umbenennen zu
-- finden. Nachgetragen wird für jedes Dokument mit Titel, dem der Titel-Eintrag (block_id '') fehlt.
INSERT INTO search_text (document_id, block_id, text)
  SELECT d.id, '', d.title FROM documents d
  WHERE trim(d.title) <> ''
    AND NOT EXISTS (SELECT 1 FROM search_text s WHERE s.document_id = d.id AND s.block_id = '');
