# Linksammlung – Entwurf (30.12.2026)

Von Phil am 30.12.2026 so bestätigt: mit Reiter „Links“, ohne Vorschaubild.

## Wozu

Links mit Titel und Beschreibung aufheben und wiederfinden. Titel und Beschreibung holt Weile von der Seite; beides bleibt
änderbar.

## Ansätze

| Ansatz | Dafür | Dagegen |
|---|---|---|
| **Link als Block, Reiter „Links“ sammelt alle** (gewählt) | wie Aufgaben: ein Link steht dort, wo er gebraucht wird, und ist trotzdem an einer Stelle zu finden; Historie, Suche und Sync gibt es schon | ein sechster Reiter |
| Nur der Block, kein Reiter | weniger Aufwand | keine Übersicht über alle Notizen |
| Eigene Tabelle oder vierte Art von Dokument | getrennt von Notizen | Historie, Sync, Papierkorb und Export müssten neu gebaut werden |

## Verhalten

- **Reiter „Links“:** ein Feld zum Suchen und Einfügen. Eine eingefügte Adresse wird sofort gespeichert, im Thema „Linksammlung“
  (wird beim ersten Mal angelegt). Neueste zuerst. Je Link: öffnen, bearbeiten, neu abrufen, Adresse kopieren, löschen; der Name
  der Notiz führt zur Stelle.
- **In einer Notiz:** Eine Adresse, die in einen leeren Absatz eingefügt wird, wird zur Karte. In einen Satz eingefügt bleibt sie ein
  gewöhnlicher Link und steht nicht im Reiter. „In Text umwandeln“ macht aus der Karte wieder einen Absatz.
- **Abruf** nur, wenn jemand hier eine Adresse einfügt oder „Neu abrufen“ wählt. Nie beim Anzeigen, durch Sync oder durch Agenten.
  Nur `http(s)`, keine Cookies, keine Skripte, höchstens 2 MB und 10 s, höchstens 5 Weiterleitungen, keine Adressen im eigenen Netz.
- **Tags** (Phil, 30.12.2026, nachträglich): dieselben wie im Text, je Link; im Reiter filterbar. `#privat` verbirgt wie überall die ganze
  Notiz für Agenten, nicht nur den Link.
- **Misslingt er,** steht statt des Titels die Domain da, mit „selbst eintragen“. Ein Titel, der nur den Dienst nennt („X“,
  „Amazon.de“), zählt als keiner.
- Was jemand selbst eingetragen hat, überschreibt ein verspäteter Abruf nicht; „Neu abrufen“ schon.
- **Kein Vorschaubild:** Es vergrößerte Bibliothek und Sync.

## Technik

- Block `bookmark` ohne Inhalt, `props: { url, title, description, tags }`. Schema 21: Eine ältere Fassung kennt den Block nicht und darf ihn nicht
  bekommen; der Sync pausiert zwischen verschiedenen Schemas.
- Ändern von außen über `TaskEdit::Link` und `open_docs`, wie Fälligkeiten. Löschen geht nur, wenn die Notiz nicht offen ist.
- Suche: Titel, Beschreibung und Adresse. Export: Link in Markdown. Agenten lesen Links in `read_note`, legen aber keine Karten an.
- Rust holt die Seite, die Oberfläche liest Titel und Beschreibung mit `DOMParser` (führt nichts aus, lädt nichts nach).
- `open_link` öffnet `http(s)`-Adressen im Browser, auch die gewöhnlichen Links in Notizen.
