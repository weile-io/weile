# Externe Sicherung per Git – Entwurf (kurz)

Stand 20.12.2026, vom Nutzer freigegeben.

## Absicht
Schutz gegen **Plattenausfall** bzw. verlorenen Rechner. Die bestehenden Sicherungen
(ARCHITECTURE 6.11, F21) liegen standardmäßig auf derselben Platte wie die Bibliothek. Weile soll
den jüngsten geprüften Stand zusätzlich in ein Git-Remote pushen.

## Ziele
- Einstellungen → Daten: „Externe Sicherung“ mit Remote-URL (HTTPS) und Token; Token im
  System-Schlüsselbund (wie Mail-Eingang), nie in der Datenbank.
- Nach jeder erfolgreichen, geprüften Datenbank-Sicherung (täglich, manuell): Commit und Push.
- Inhalt des Commits: `weile.db` (die eben geprüfte Sicherung), `attachments/` (gleiche Struktur
  wie in der Bibliothek), `markdown/` (Markdown-Export zum Lesen).
- Ein Klon des Zweigs ist **direkt eine Bibliothek**: wiederherstellen = klonen, dann
  „Andere Bibliothek öffnen …“. Kein eigener Wiederherstellen-Dialog.
- Backup-Ansicht zeigt den letzten erfolgreichen Push; älter als 3 Tage → deutlicher Hinweis.
  Fehler beim Push werden wie Backup-Warnungen gemeldet.

## Nicht-Ziele
- Kein Versionsverlauf der Datenbank im Remote (die Stände bleiben lokal, 7/4/12).
- Kein SSH in der ersten Version. Keine Verschlüsselung (bleibt offen, s. 6.11).
- Kein Aufteilen großer Datenbanken; ein Remote-Limit (z. B. 100 MB je Datei bei GitHub,
  Trainingswissen, nicht geprüft) führt zu einer klaren Fehlermeldung.
- Keine Synchronisation zwischen Geräten.

## Anti-Ziele
- Endgültig gelöschte Daten dürfen nicht dauerhaft im Remote bleiben (Zusage aus 6.11).
- Ein still ausfallender Push.

## Vorgehen (Ansätze)
- **Gewählt:** ein Zweig `weile-backup`, jeder Push ist **ein einzelner Commit ohne Eltern**
  (Force-Push). Das Remote enthält so nur den jüngsten Stand; Anhänge, die das Remote schon hat,
  werden nicht erneut übertragen (Objekte des vorherigen Commits sind bekannt). Nach Garbage
  Collection auf dem Server sind gelöschte Daten weg (Zeitpunkt bestimmt der Server – Hinweis in
  der UI).
- Verworfen: Datenbank-Historie in Git (wächst unbegrenzt, bricht die Löschzusage); nur
  Markdown/JSON-Export pushen (nicht wiederherstellbar, F7).

## Entscheidungen des Umsetzers (nicht vom Nutzer)
- `git2` (libgit2, vendored, HTTPS) statt System-`git`: kein installiertes Git nötig.
- Arbeitsverzeichnis des lokalen Git-Repos: `<Backup-Ordner>/git/` (nur bare Repo + Index,
  Dateien werden direkt als Blobs geschrieben, kein Checkout).
- Push läuft im Hintergrund-Thread, blockiert die UI nicht; höchstens ein Push gleichzeitig.
- Markdown kommt aus dem Rust-Wandler der Agenten (`weile-mcp/markdown.rs`), nicht aus dem
  BlockNote-Export im Frontend: Der Push läuft ohne Oberfläche. Verlustbehaftet (Farben,
  Ausrichtung), reicht zum Lesen.
- Neue Crate `weile-offsite` (wie `weile-mail`), damit `git2` nicht in `weile-core` landet.
