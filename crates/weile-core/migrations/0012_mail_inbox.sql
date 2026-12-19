-- Mail-Eingang (F11): welche Mails schon eine Notiz geworden sind. Schützt vor Dubletten, wenn
-- das Verschieben auf dem Server nach dem Import scheitert und die Mail beim nächsten Abruf wieder
-- im Posteingang liegt. Schlüssel: SHA-256 der Message-ID (ohne sie: der ganzen Mail), damit nach
-- dem endgültigen Löschen der Notiz nichts Lesbares über die Mail übrig bleibt.
CREATE TABLE mail_imports (
  message_key TEXT PRIMARY KEY,
  document_id TEXT REFERENCES documents(id) ON DELETE SET NULL,
  imported_at INTEGER NOT NULL
);
