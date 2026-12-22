# Claude Desktop anbinden – Design

Stand 22.12.2026. Weg (Brücke in Weile, für alle Nutzer) vom Nutzer gewählt; mit „Festlegung“
markierte Punkte sind Vorschläge und beim Lesen zu prüfen.

## Ziel und Warum

Wer Weile nutzt, soll seine Notizen auch in Claude Desktop verwenden können, nicht nur in Claude
Code: ohne Node, ohne Terminal, mit denselben Freigaben und demselben Zugriffsprotokoll.

Heute geht das nicht: Weiles MCP-Server spricht HTTP auf `127.0.0.1`. „Custom Connectors“ werden
laut Anthropics Hilfe von deren Servern aus verbunden und erreichen ihn nicht. Lokale Server startet
Claude Desktop als Programm und spricht über stdin/stdout (stdio) mit ihnen.

**Nicht-Ziele:** Weile aus claude.ai oder der Handy-App erreichen; ohne laufendes Weile auf Notizen
zugreifen; neue Werkzeuge; Eintrag im Connector-Verzeichnis.

**Darf nicht passieren:** Der Server wird von außen erreichbar; Weile beschädigt die Konfiguration
von Claude Desktop; ein Schreibaufruf wird doppelt ausgeführt.

## Wege

| Weg | Dafür | Dagegen |
|---|---|---|
| A: `mcp-remote` in die Config | kein Code | braucht Node; Token in der Config; fremdes Paket sieht alle Daten |
| **B: Brücke in Weile (gewählt)** | nichts zu installieren; Freigaben und Protokoll gelten | Code; auf drei Systemen zu prüfen |
| C: Erweiterung (`.mcpb`) | Installation per Klick | zusätzliches Paket je Release; braucht ebenfalls eine Brücke |

C kann später auf B aufsetzen.

## Verhalten

1. Einstellungen → KI-Agenten zeigt bei laufendem Zugang neben dem Befehl für Claude Code einen
   JSON-Block für Claude Desktop mit „Kopieren“ und einer kurzen Anleitung. Er enthält den Pfad zum
   Programm und `--mcp-stdio`, **kein Token**. *Geändert auf Wunsch des Nutzers (22.12.2026):* Ein
   Knopf „In Claude Desktop eintragen“ ergänzt die Datei; der Block bleibt zum Eintragen von Hand.
   Alle anderen Einträge bleiben unverändert, vorher entsteht eine Kopie, und eine fehlerhafte Datei
   wird gemeldet statt überschrieben. Der Eintrag heißt je Umgebung `weile`, `weile-test`, `weile-dev`.
2. Claude Desktop startet `weile --mcp-stdio`. Es öffnet kein Fenster, holt kein laufendes Fenster
   nach vorn und öffnet die Bibliothek nicht.
3. Die Werkzeugliste kommt aus dem Programm selbst. Claude Desktop darf also **vor** Weile starten.
4. Jeder Werkzeugaufruf geht einzeln an das laufende Weile. Läuft es nicht oder ist der Zugang aus,
   bekommt Claude: „Weile is not running, or access for AI agents is turned off. Ask the user to
   start Weile and check Settings → AI agents.“ Danach geht es ohne Neustart von Claude weiter.
5. Neues Token, anderer Port und Neustart von Weile wirken ohne Änderung in Claude Desktop.
6. Ein Aufruf wird höchstens einmal gesendet. Bricht die Verbindung danach ab, sagt die Meldung,
   dass er ausgeführt worden sein kann.

## Technik

- **`agent.json`** im Konfigurationsordner der App (`<config>/<identifier>/`), Inhalt
  `{"url": "...", "token": "..."}`. Weile schreibt sie, sobald der Server läuft, und löscht sie beim
  Anhalten und Beenden. Unter Unix mit Rechten `0600`; unter Windows gelten die Rechte des
  Benutzerprofils. Nach einem Absturz kann sie liegen bleiben: Dann lehnt der Port die Verbindung ab,
  und es kommt dieselbe Meldung wie in 4.
  Festlegung, abweichend von der ersten Skizze (Einstellungen aus der Datenbank lesen): Die Brücke
  bräuchte sonst Bibliotheksort und eine zweite Verbindung zur Datenbank, was ARCHITECTURE.md 6.9
  bewusst vermeidet.
- **Brücke** in `crates/weile-mcp/src/bridge.rs` mit `rmcp`: nach Claude ein Server über stdio, nach
  Weile ein Client je Aufruf. Proxy-Einstellungen des Systems gelten für `127.0.0.1` nicht.
- **Umgebungen:** Jede liest ihre eigene `agent.json`; TEST trifft nie die echte Bibliothek.
- **Sicherheit:** Der HTTP-Server bleibt unverändert. Neu ist: Das Token liegt im Klartext auch in
  `agent.json`. Es steht schon im Klartext in der Datenbank; außerhalb des Bibliotheksordners kommt
  eine Stelle dazu, solange der Zugang läuft.

## Grenzen und Ungeprüftes

- **Windows:** Weile ist dort ein GUI-Programm. Dass stdin/stdout ankommen, wenn ein anderes Programm
  sie übergibt, ist Trainingswissen. Die Prüfung läuft im Bundle-Workflow am Release-Build.
- **Windows, Update:** Solange Claude Desktop läuft, läuft auch die Brücke und hält die `.exe`. Vor
  dem Update Claude Desktop beenden.
- **Windows, Config:** Mehrere Nutzerberichte nennen für die Store-Fassung eine andere Datei, als „Edit
  Config“ öffnet; der Knopf trägt in beide ein. Laut solchen Berichten überschreibt Claude Desktop die
  Datei gelegentlich selbst; dann zeigt Weile den Knopf wieder. Ungeprüft.
- **macOS:** Aus dem Download-Ordner gestartet, läuft die App unter einem wechselnden Pfad
  („App Translocation“). Dann zeigt Weile statt des Blocks den Hinweis, es erst in „Programme“ zu
  verschieben.
- **Linux, AppImage:** Der Pfad kommt aus `APPIMAGE`, denn der innere Pfad wechselt je Start.
- **Echtes Claude Desktop** ist hier nicht verfügbar und muss von Hand getestet werden.
