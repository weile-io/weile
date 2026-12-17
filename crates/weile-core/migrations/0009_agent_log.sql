-- Zugriffsprotokoll für KI-Agenten (MCP): welches Werkzeug wann mit welchen Angaben aufgerufen
-- wurde und welche Dokumente bzw. Personen dabei an den Agenten gingen. Nur IDs, keine Inhalte;
-- Titel löst die Anzeige auf. Begrenzt auf 90 Tage und 2000 Einträge (agent_log.rs).
CREATE TABLE agent_log (
  id    INTEGER PRIMARY KEY AUTOINCREMENT,
  at    INTEGER NOT NULL,
  tool  TEXT NOT NULL,
  args  TEXT NOT NULL DEFAULT '',
  ok    INTEGER NOT NULL,
  refs  TEXT NOT NULL DEFAULT '[]'
);
CREATE INDEX idx_agent_log_at ON agent_log(at);
