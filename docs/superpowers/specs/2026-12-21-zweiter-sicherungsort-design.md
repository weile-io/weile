# Zweiter Sicherungsort – Entwurf (kurz)

Stand 21.12.2026, vom Nutzer freigegeben. Ersetzt den verworfenen Entwurf „Externe Sicherung per
Git“ (20.12.2026).

## Absicht
Schutz gegen **Plattenausfall** bzw. verlorenen Rechner. Die Sicherungen (ARCHITECTURE 6.11, F21)
liegen standardmäßig auf derselben Platte wie die Bibliothek. Weile kopiert jede geprüfte Sicherung
zusätzlich in einen zweiten Ordner, typischerweise einen Cloud-Ordner; das Hochladen übernimmt der
Sync-Dienst. Welcher Dienst, ist für Weile gleichgültig.

## Ziele
- Einstellungen → Daten → Backups: „Zweiter Sicherungsort …“ (Ordnerdialog), „Entfernen“.
  Erkennt `library::sync_service` einen Dienst, steht er als Info daneben („Wird von iCloud Drive
  hochgeladen“). Einstellung nur vom Backend schreibbar.
- **Kopieren:** nach jeder Sicherung und bei der stündlichen Prüfung alle lokalen Sicherungen, die im
  zweiten Ordner fehlen, dorthin kopieren (temporäre Datei, dann umbenennen), jede Kopie mit
  `backup::verify` prüfen; Anhänge nach `<zweiter Ordner>/attachments/` spiegeln (nur ergänzen).
  Nicht erreichbarer Ordner: Fehler melden, beim nächsten Mal nachholen.
- **Aufräumen:** im zweiten Ordner dieselbe Aufbewahrung (7/4/12, Sonderfälle 30 Tage), aber nur für
  Sicherungen **dieser** Bibliothek. Dafür bekommt jede Bibliothek eine feste Kennung (Einstellung
  `libraryId`, UUID, beim Öffnen angelegt, falls sie fehlt). Sie steht in jeder Sicherung mit drin;
  Sicherungen mit anderer oder fehlender Kennung bleiben unangetastet.
- **Warnung:** neueste Kopie im zweiten Ordner älter als **3 Tage** oder Ordner nicht erreichbar →
  deutlicher Hinweis in der Backup-Ansicht und als Backup-Warnung.
- **Wiederherstellen auf einem neuen Rechner:** Ansicht „Speicherort“ → „Bibliothek aus Sicherung
  anlegen …“: Sicherungsdatei wählen, leeren Ordner wählen; Weile prüft die Sicherung, legt sie als
  `weile.db` an, kopiert `attachments/` von neben der Sicherung (soweit vorhanden) und öffnet die
  Bibliothek wie „Andere Bibliothek öffnen …“. Die Kennung kommt aus der Sicherung mit; die
  wiederhergestellte Bibliothek setzt dieselbe Reihe im zweiten Ordner fort.

## Nicht-Ziele
- Keine Verschlüsselung (später möglich, s. 6.11). Keine eigenen Zugangsdaten, kein Upload durch
  Weile, keine Prüfung, ob der Sync-Dienst hochgeladen hat.
- Keine häufigeren Sicherungen (weiter täglich und vor Migration/Wiederherstellung/Umzug).
- Anhänge im zweiten Ordner werden nicht aufgeräumt (wie im ersten, offener Punkt).

## Anti-Ziele
- Eine Sicherung, die still ausfällt.
- Die Aufbewahrung löscht Sicherungen einer anderen Bibliothek im selben Ordner.
- Wiederherstellen nur per Handarbeit.

## Ansätze
- **Gewählt: zweiter Ordner (A).** Klein, baut auf `backup.rs` auf, Wiederherstellen aus einer
  `.db`-Datei, keine Zugangsdaten.
- Verworfen: Git-Push (Binärdatei, schwere Abhängigkeit, Token, Historie widerspricht der
  Löschzusage); rustic/restic (Verschlüsselung und Deduplizierung, aber Schlüssel-Risiko,
  aufwendige Wiederherstellung, junge Bibliothek, im Cloud-Ordner keine Upload-Gewissheit);
  Transaktionslog (Litestream / SQLite-Session) – die Blockhistorie enthält die Geschichte schon,
  Gewinn nur weniger Verlust zwischen zwei Sicherungen, bei deutlich anfälligerer Wiederherstellung.
- Nur den vorhandenen Backup-Ordner in die Cloud legen: geht heute schon, dann aber keine lokale
  Kopie mehr.

## Entscheidungen des Umsetzers (nicht vom Nutzer)
- Einstellung `secondBackupDir` (JSON-String, leer = aus), geschützt wie `backupDir`.
- Erste Kopie beim Einrichten sofort (alle vorhandenen lokalen Sicherungen).
- Kennung beim Aufräumen aus jeder Sicherung lesen (nur lesend öffnen); höchstens ~25 Dateien.
- Das Kopieren läuft im Hintergrund-Thread ohne gehaltenen Store-Lock (Dateien sind fertig und
  unveränderlich).
