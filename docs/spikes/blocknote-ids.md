# Spike: Block-IDs in BlockNote 0.57.1

**Frage:** Behält BlockNote die Block-IDs bei typischen Bearbeitungen stabil? Davon hängt die
Block-Historie ab (ARCHITECTURE.md, Risiko 3).

**Methode:** `spikes/blocknote-ids/run.mjs` startet einen minimalen Vite/React-Editor
(`@blocknote/react` + `@blocknote/mantine` 0.57.1) und führt in Chromium (Playwright) echte
Tastatureingaben aus. Für jedes Szenario wird der Dokumentbaum vorher/nachher sowie die
`getChanges()`-Liste protokolliert. Ausführen: `npm install && PLAYWRIGHT_PATH=<pfad> node run.mjs`.

Ausgeführt am 06.12.2026, Chromium headless, Linux.

## Ergebnis

| Bearbeitung | Verhalten der IDs |
|---|---|
| Enter **mitten** im Text | Der Block **vor** dem Cursor behält ID und Text-Anfang; der Rest wandert in einen **neuen** Block (neue ID). `getChanges`: `insert` + `update`. |
| Enter am **Anfang** | Neuer leerer Block davor (neue ID); der ursprüngliche Block bleibt unverändert. |
| Enter am **Ende** | Neuer leerer Block danach (neue ID). |
| Backspace am Anfang / Delete am Ende (Zusammenführen) | Der **obere** Block behält seine ID und bekommt den Text; der untere wird gelöscht (`delete` + `update`). |
| Aus-/Einrücken (Shift+Tab) | ID bleibt, nur `move`. |
| Typ ändern (`# ` → Überschrift) | ID bleibt, nur `update`. |
| Verschieben (`moveBlocksDown`) | IDs bleiben, nur `move`. |
| Löschen, dann Strg+Z | **Dieselbe ID** kommt zurück (`insert` mit `source: undo`). |
| Einfügen (Paste) von Text in einen Block | Ziel-Block behält ID (`update`, `source: paste`). |
| Ausschneiden + als neuer Block einfügen | Eingefügter Block bekommt eine **neue** ID. |

In keinem Szenario entstanden doppelte IDs.

## Folgen für das Design

- Die Annahme „ID = Identität eines Blocks“ trägt. Die Block-Historie aus ARCHITECTURE.md bleibt
  unverändert.
- Teilen erzeugt für den abgetrennten Teil eine neue Historie; der Ursprungsblock zeigt ein
  `update` (gekürzter Text). Zusammenführen zeigt beim oberen Block ein `update`, der untere endet mit
  `delete`. Eine Herkunftskette („Absatz B stammt aus A“) gibt es damit nicht – akzeptiert.
- Undo nach Löschen setzt dieselbe ID fort: In der Historie folgt auf `delete` wieder eine Version.
  Die Rekonstruktion muss daher **nach** einem `delete` erneut auftretende Versionen zulassen
  (Abfrage „letzte Version ≤ T“ deckt das ab).
- Ausschneiden/Einfügen (auch Verschieben per Zwischenablage) erscheint als `delete` + `create` mit
  neuer ID. Die Historie geht dabei nicht verloren, sie hängt nur am alten Block.

## Nicht getestet

- Drag & Drop über den Seitengriff, Mehrfachauswahl ganzer Blöcke, Einfügen mehrerer Blöcke aus
  externen Quellen (HTML/Markdown), Tabellen.
- Undo/Redo über mehrere Schritte und Zusammenspiel mit dem Speichern in Rust.
- Andere Engines (WebKit unter macOS/Linux in Tauri, WebView2 unter Windows).

## Rohdaten

| Szenario | Vorher | Nachher | getChanges() | doppelte IDs |
|---|---|---|---|---|
| Teilen: Enter mitten in „Hallo| Welt“ | dfe47b25:"Hallo Welt" · c156c18a:"Zweiter Absatz" · fe542182:bulletListItem "Punkt A" · d4320bfa:  bulletListItem "Kind A1" | dfe47b25:"Hallo" · 480c7dab:" Welt" · c156c18a:"Zweiter Absatz" · fe542182:bulletListItem "Punkt A" · d4320bfa:  bulletListItem "Kind A1" | insert:480c7dab(local), update:dfe47b25(local) | nein |
| Teilen: Enter am Anfang von „|Hallo Welt“ | 328a9fa2:"Hallo Welt" · c3d91013:"Zweiter Absatz" · 85cb492a:bulletListItem "Punkt A" · 5bfbbbfd:  bulletListItem "Kind A1" | dfbf4b8c:"" · 328a9fa2:"Hallo Welt" · c3d91013:"Zweiter Absatz" · 85cb492a:bulletListItem "Punkt A" · 5bfbbbfd:  bulletListItem "Kind A1" | insert:dfbf4b8c(local) | nein |
| Teilen: Enter am Ende von „Hallo Welt|“ | cfa63e83:"Hallo Welt" · 48c2f525:"Zweiter Absatz" · 6be814f6:bulletListItem "Punkt A" · 4dd3615c:  bulletListItem "Kind A1" | cfa63e83:"Hallo Welt" · f87c2cb0:"" · 48c2f525:"Zweiter Absatz" · 6be814f6:bulletListItem "Punkt A" · 4dd3615c:  bulletListItem "Kind A1" | insert:f87c2cb0(local) | nein |
| Zusammenführen: Backspace am Anfang von „|Zweiter Absatz“ | 1a3772d1:"Hallo Welt" · 7cfb750f:"Zweiter Absatz" · 95c2a7b9:bulletListItem "Punkt A" · e08eb629:  bulletListItem "Kind A1" | 1a3772d1:"Hallo WeltZweiter Absatz" · 95c2a7b9:bulletListItem "Punkt A" · e08eb629:  bulletListItem "Kind A1" | delete:7cfb750f(local), update:1a3772d1(local) | nein |
| Zusammenführen: Delete am Ende von „Hallo Welt|“ | 44e3340f:"Hallo Welt" · 46ed9418:"Zweiter Absatz" · ad08e69d:bulletListItem "Punkt A" · 9dd90c05:  bulletListItem "Kind A1" | 44e3340f:"Hallo WeltZweiter Absatz" · ad08e69d:bulletListItem "Punkt A" · 9dd90c05:  bulletListItem "Kind A1" | delete:46ed9418(local), update:44e3340f(local) | nein |
| Ausrücken: Shift+Tab in „Kind A1“ | 39817ed2:"Hallo Welt" · e0ce03d6:"Zweiter Absatz" · 6854a177:bulletListItem "Punkt A" · ca9b4f4d:  bulletListItem "Kind A1" | 39817ed2:"Hallo Welt" · e0ce03d6:"Zweiter Absatz" · 6854a177:bulletListItem "Punkt A" · ca9b4f4d:bulletListItem "Kind A1" | move:ca9b4f4d(local) | nein |
| Typ ändern: „# “ am Anfang tippen | 453d84e7:"Hallo Welt" · 2db2c944:"Zweiter Absatz" · 0e5f9edb:bulletListItem "Punkt A" · 1aa96a23:  bulletListItem "Kind A1" | 453d84e7:"Hallo Welt" · 2db2c944:heading "Zweiter Absatz" · 0e5f9edb:bulletListItem "Punkt A" · 1aa96a23:  bulletListItem "Kind A1" | update:2db2c944(local), update:2db2c944(local), update:2db2c944(local) | nein |
| Verschieben: moveBlocksDown auf „Hallo Welt“ | 042d480d:"Hallo Welt" · 02c098f8:"Zweiter Absatz" · f8f498cc:bulletListItem "Punkt A" · 9e72943a:  bulletListItem "Kind A1" | 02c098f8:"Zweiter Absatz" · 042d480d:"Hallo Welt" · f8f498cc:bulletListItem "Punkt A" · 9e72943a:  bulletListItem "Kind A1" | move:02c098f8(local) | nein |
| Löschen + Undo: „Zweiter Absatz“ entfernen, dann Strg+Z | cfea0c52:"Hallo Welt" · a3fed8c9:"Zweiter Absatz" · 1e52c093:bulletListItem "Punkt A" · a3fa7495:  bulletListItem "Kind A1" | cfea0c52:"Hallo Welt" · a3fed8c9:"Zweiter Absatz" · 1e52c093:bulletListItem "Punkt A" · a3fa7495:  bulletListItem "Kind A1" | delete:a3fed8c9(local), insert:a3fed8c9(undo) | nein |
| Kopieren & Einfügen: Text von „Hallo Welt“ (Strg+A, Strg+C) ans Ende von „Kind A1“ | 060849bd:"Hallo Welt" · df00327d:"Zweiter Absatz" · 62fa168c:bulletListItem "Punkt A" · a479addd:  bulletListItem "Kind A1" | 060849bd:"Hallo Welt" · df00327d:"Zweiter Absatz" · 62fa168c:bulletListItem "Punkt A" · a479addd:  bulletListItem "Kind A1Hallo Welt" | update:a479addd(paste) | nein |
| Ausschneiden & Einfügen: „Zweiter Absatz“ (Block markieren, Strg+X, ans Ende) | f75d2fd5:"Hallo Welt" · d042f71c:"Zweiter Absatz" · 17d85edc:bulletListItem "Punkt A" · e06e73a5:  bulletListItem "Kind A1" | f75d2fd5:"Hallo Welt" · d042f71c:"" · 17d85edc:bulletListItem "Punkt A" · e06e73a5:  bulletListItem "Kind A1" · 85bf364a:  bulletListItem "Zweiter Absatz" | update:d042f71c(local), insert:85bf364a(local), update:85bf364a(paste) | nein |
