-- Verschickte Erinnerungen an fällige Aufgaben. Schlüssel enthält die Fälligkeit: Wird sie
-- geändert, wird wieder erinnert. Nicht abgeleitet, wird also beim Speichern nicht neu geschrieben.
CREATE TABLE reminders_sent (
  document_id TEXT NOT NULL,
  block_id    TEXT NOT NULL,
  due_at      INTEGER NOT NULL,
  sent_at     INTEGER NOT NULL,
  PRIMARY KEY (document_id, block_id, due_at)
);
