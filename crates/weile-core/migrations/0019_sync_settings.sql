-- Sync Etappe 5: Einstellungen, die auf allen Geräten gleich sind (Spec 5).
--
-- Je Schlüssel eine veränderliche Zeile wie ein Kalender-Abo: Ändern erhöht `rev`, stempelt `hlc`
-- neu und protokolliert den Schlüssel; beim Einspielen gewinnt der höhere `(hlc, origin_device)`.
-- `value` ist JSON; `null` heißt entfernt. Listen stehen als ein Schlüssel je Eintrag
-- (`calendar.myEmails:<adresse>`, `unlinkedHidden:<dokument>:<person>`), damit sich zwei Geräte
-- nichts überschreiben.

-- SQLite kann eine CHECK-Klausel nicht ändern: `sync_changes` wird neu aufgebaut wie in 0018.
CREATE TABLE sync_changes_new (
  origin_device TEXT NOT NULL,
  seq           INTEGER NOT NULL,
  kind          TEXT NOT NULL CHECK (kind IN ('block','structure','document','person','deletion',
                  'calendar','event_note','mail_import','reminder','attachment','device_removal',
                  'setting')),
  uid           TEXT NOT NULL UNIQUE,
  rev           INTEGER NOT NULL,
  hlc           INTEGER NOT NULL,
  PRIMARY KEY (origin_device, seq)
);
INSERT INTO sync_changes_new (origin_device, seq, kind, uid, rev, hlc)
SELECT origin_device, seq, kind, uid, rev, hlc FROM sync_changes;
DROP TABLE sync_changes;
ALTER TABLE sync_changes_new RENAME TO sync_changes;
CREATE INDEX idx_sync_changes_hlc ON sync_changes(hlc);

CREATE TABLE sync_settings (
  key           TEXT PRIMARY KEY,
  value         TEXT NOT NULL,
  origin_device TEXT NOT NULL,
  hlc           INTEGER NOT NULL,
  rev           INTEGER NOT NULL
);

-- Bestand mit `hlc = 0`: Wann er entstand, steht nirgends, und jede spätere Änderung soll gewinnen.
-- Haben zwei gekoppelte Geräte verschiedene Werte, gilt nach dem Abgleich der des Geräts mit der
-- größeren Kennung. Das leere Gerät ordnet `Store::with_device` zu. Unlesbares wird übersprungen:
-- überall CASE, weil SQLite die Reihenfolge der Bedingungen in WHERE nicht zusichert und
-- `json_each` und `json_type` an kaputtem JSON scheitern. Was hier entsteht, muss die Prüfung in
-- `sync::settings` bestehen, sonst wiesen die Gegenstellen das Paket ab.
INSERT INTO sync_settings (key, value, origin_device, hlc, rev)
SELECT key, trim(value), '', 0, 1 FROM settings
WHERE key = 'contextWindowHours'
  AND CASE WHEN NOT json_valid(value) OR length(value) > 100 THEN 0
           WHEN json_type(value) NOT IN ('integer', 'real') THEN 0
           ELSE json_extract(value, '$') BETWEEN -1e15 AND 1e15 END;

-- 09:00 ist die Vorgabe und stand auch da, wenn nie jemand eine Uhrzeit gewählt hat: Sie gilt weiter, aber
-- eine gewählte Uhrzeit des anderen Geräts soll gewinnen.
INSERT INTO sync_settings (key, value, origin_device, hlc, rev)
SELECT 'reminderTime', json_quote(json_extract(value, '$.allDayTime')), '', 0, 1 FROM settings
WHERE key = 'reminders'
  AND CASE WHEN NOT json_valid(value) THEN 0
           WHEN json_type(value, '$.allDayTime') IS NOT 'text' THEN 0
           ELSE json_extract(value, '$.allDayTime') GLOB '[0-2][0-9]:[0-5][0-9]'
                AND json_extract(value, '$.allDayTime') < '24:00'
                AND json_extract(value, '$.allDayTime') <> '09:00' END;

-- Beide Listen hat `sync::settings::prepare_migration` eben durch ihre fertigen Schlüssel ersetzt.
INSERT OR IGNORE INTO sync_settings (key, value, origin_device, hlc, rev)
SELECT j.value, 'true', '', 0, 1
FROM settings s,
     json_each(CASE WHEN s.key IN ('calendar.myEmails', 'unlinkedHidden') THEN s.value ELSE '[]' END) j;

-- `reminders` bleibt je Gerät und sagt nur noch, ob erinnert wird.
DELETE FROM settings
WHERE key IN ('contextWindowHours', 'calendar.myEmails', 'unlinkedHidden')
   OR (key = 'reminders'
       AND CASE WHEN NOT json_valid(value) THEN 1
                ELSE COALESCE(json_type(value, '$.enabled'), '') NOT IN ('true', 'false') END);
UPDATE settings
SET value = CASE json_type(value, '$.enabled') WHEN 'true' THEN '{"enabled":true}'
                                               ELSE '{"enabled":false}' END
WHERE key = 'reminders';

-- Protokolleinträge des leeren Geräts hinter dessen bisherige `seq`.
INSERT INTO sync_changes (origin_device, seq, kind, uid, rev, hlc)
SELECT '', COALESCE((SELECT MAX(v) FROM (
            SELECT last_seq AS v FROM sync_seq WHERE origin_device = ''
            UNION ALL SELECT MAX(seq) FROM sync_changes WHERE origin_device = '')), 0)
         + ROW_NUMBER() OVER (ORDER BY key),
       'setting', key, rev, hlc
FROM sync_settings;
INSERT INTO sync_seq (origin_device, last_seq)
SELECT '', MAX(seq) FROM sync_changes WHERE origin_device = '' HAVING COUNT(*) > 0
ON CONFLICT(origin_device) DO UPDATE SET last_seq = MAX(last_seq, excluded.last_seq);
