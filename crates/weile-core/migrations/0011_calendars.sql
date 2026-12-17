-- Kalender-Abos (ICS-URL), ihre zuletzt abgerufenen Termine und welche Notiz zu welchem Termin
-- angelegt wurde. Die Termine sind ein Zwischenspeicher: jeder Abruf ersetzt sie vollständig.
CREATE TABLE calendars (
  id          TEXT PRIMARY KEY,
  name        TEXT NOT NULL,
  url         TEXT NOT NULL,           -- enthält oft ein Geheimnis (privater Link)
  created_at  INTEGER NOT NULL,
  fetched_at  INTEGER,                 -- letzter erfolgreicher Abruf
  error       TEXT NOT NULL DEFAULT '',-- letzter Fehler, leer = in Ordnung
  warnings    TEXT NOT NULL DEFAULT '[]'
);

CREATE TABLE calendar_events (
  calendar_id TEXT NOT NULL REFERENCES calendars(id) ON DELETE CASCADE,
  uid         TEXT NOT NULL,
  instance    INTEGER NOT NULL,        -- ursprünglicher Beginn bei Serien, sonst 0
  start_at    INTEGER NOT NULL,
  end_at      INTEGER NOT NULL,
  all_day     INTEGER NOT NULL,
  tz          TEXT NOT NULL DEFAULT '',
  summary     TEXT NOT NULL DEFAULT '',
  location    TEXT NOT NULL DEFAULT '',
  description TEXT NOT NULL DEFAULT '',
  attendees   TEXT NOT NULL DEFAULT '[]',
  PRIMARY KEY (calendar_id, uid, instance)
);
CREATE INDEX idx_calendar_events_start ON calendar_events(start_at);

-- Notiz zu einem Termin: Der Termin erscheint dann nicht mehr blass in der Timeline.
CREATE TABLE event_notes (
  calendar_id TEXT NOT NULL,
  uid         TEXT NOT NULL,
  instance    INTEGER NOT NULL,
  document_id TEXT NOT NULL REFERENCES documents(id) ON DELETE CASCADE,
  PRIMARY KEY (calendar_id, uid, instance)
);
CREATE INDEX idx_event_notes_document ON event_notes(document_id);
