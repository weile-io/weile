-- Index auf die Dauer einer Blockfassung (vom ersten bis zum letzten zusammengefassten Bearbeiten).
--
-- „Parallel bearbeitet“ sucht Fassungen anderer Dokumente, die sich zeitlich mit denen des
-- Dokuments überschneiden. Eine Fassung kann beliebig lange dauern (Zusammenfassen, solange in
-- kurzen Abständen weiter bearbeitet wird); deshalb hatte die Abfrage keine untere Zeitgrenze und
-- las alle Fassungen der Bibliothek (20 000 Notizen: über 0,5 s). Mit der längsten Dauer – über
-- diesen Index sofort bekannt – folgt eine Grenze für `valid_from`, und `idx_bv_time` greift.
CREATE INDEX idx_bv_span ON block_versions((last_edit - valid_from));
