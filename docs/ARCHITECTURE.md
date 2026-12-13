# Weile – Architektur & Datenmodell (Entwurf v0.3)

> Status: **Entwurf zur Prüfung.** Noch kein Code. Alles hier ist verhandelbar; offene Punkte stehen
> am Ende unter [Offene Fragen](#9-offene-fragen) und [Risiken](#8-risiken).

## 1. Ziel

Eine lokale Desktop-App für Notizen/Dokumente, bei der der **Zeitpunkt** der primäre Bezugspunkt ist.

- Mit **einem Klick** ein neues Dokument anlegen (Ankerzeitpunkt = jetzt).
- Bearbeiten in einem **block-basierten Editor** ([BlockNote](https://www.blocknotejs.org/)).
- **Zeitlicher Kontext steht im Vordergrund:** Timeline als Startansicht, im Dokument eine
  Seitenleiste mit dem, was zeitlich drumherum passiert ist.
- **Zusätzlich** explizite Verknüpfungen: Links zwischen Dokumenten und Backlinks.
- **Vollständige Historie pro Block:** Für jeden Zeitpunkt lässt sich rekonstruieren, wie ein
  Dokument aussah.

Nicht-Ziele für v1: Mehrbenutzerbetrieb, Sync zwischen Geräten, Server, Mobile.

## 2. Getroffene Entscheidungen

| Thema          | Entscheidung                                                                  |
|----------------|--------------------------------------------------------------------------------|
| Plattform      | Desktop-App, **Tauri v2**                                                      |
| Backend        | **Rust** (Tauri-Core)                                                          |
| Speicher       | **SQLite** (eine Datei im App-Datenverzeichnis), FTS5 für Volltextsuche. Geplant: wählbarer Bibliotheksordner mit Backups und Anhängen (6.11) |
| Frontend       | **React + TypeScript + Vite**                                                  |
| Editor         | **BlockNote** (`@blocknote/core`, `@blocknote/react`, `@blocknote/mantine`; MPL-2.0) – **keine `@blocknote/xl-*`-Pakete** (GPL-3.0/kommerziell) |
| Zeitmodell     | Ankerzeitpunkt pro Dokument (Default „jetzt“, editierbar) **+** Block-Historie  |
| Hauptansicht   | Timeline + zeitliche Kontext-Seitenleiste; Links/Backlinks ergänzend           |

Referenz für den Stack ist [Tolaria](https://github.com/refactoringhq/tolaria) (Tauri v2, React,
TypeScript). **Bewusste Abweichungen** von Tolaria:

- Tolaria speichert Markdown-Dateien (Dateisystem = Quelle der Wahrheit) mit einem JSON-Cache.
  Wir speichern in **SQLite**, weil zeitliche Abfragen und Block-Historie der Kern sind und BlockNote
  JSON als einzig verlustfreies Format empfiehlt (Markdown-Export ist laut Doku „lossy“).
- Editor wie bei Tolaria: BlockNote (Blok wurde geprüft und wegen geringer Verbreitung verworfen,
  siehe [Abschnitt 11](#11-editor-entscheidung-blocknote-statt-blok)).
- Tolaria ist AGPL-3.0 – **wir übernehmen keinen Code**, nur Ideen zum Stack.

## 3. Systemübersicht

```
┌──────────────────────────── Tauri-Fenster (WebView) ────────────────────────────┐
│ React-App                                                                       │
│  ├─ TimelineView        (Startansicht, Dokumente nach Ankerzeit)                │
│  ├─ DocumentView                                                                │
│  │   ├─ AnchorTimePicker                                                        │
│  │   ├─ EditorAdapter ── BlockNote (useCreateBlockNote, onChange)               │
│  │   └─ ContextSidebar  (zeitlich nah · gleichzeitig bearbeitet · Backlinks)    │
│  ├─ HistoryView         (Dokument zum Zeitpunkt X, Zeitschieberegler)           │
│  └─ api/  typisierte Wrapper um Tauri invoke()                                  │
└───────────────────────────────┬─────────────────────────────────────────────────┘
                                │ invoke (JSON, serde)
┌───────────────────────────────▼─────────────────────────────────────────────────┐
│ Rust (src-tauri)                                                                │
│  commands/   dünne Tauri-Commands, nur Validierung + Delegation                 │
│  service/    documents, save (Diff), history (Rekonstruktion), context, links   │
│  model/      Document, Block (serde-Typen für BlockNotes JSON)                   │
│  db/         Verbindung, Migrationen, Repositories (SQL)                        │
└───────────────────────────────┬─────────────────────────────────────────────────┘
                                │
                       SQLite (WAL) – context.db
```

**Grundsatz:** Die Logik (Diff, Versionierung, Kontext-Abfragen) liegt **in Rust**, nicht im
Frontend. Das Frontend schickt beim Speichern den kompletten Editor-Stand; Rust entscheidet, was
sich geändert hat. Das hält die Historie konsistent, egal welche Editor-Events es gibt, und ist ohne
UI testbar.

## 4. Zeitmodell

- **Speicherung:** Alle Zeitpunkte als `INTEGER` = Unix-Millisekunden **UTC**.
- **Anzeige-Zeitzone:** Zum Ankerzeitpunkt wird zusätzlich die IANA-Zeitzone gespeichert
  (`anchor_tz`, z. B. `Europe/Berlin`), damit „Meeting um 14:00“ auch nach einer Reise korrekt
  angezeigt wird.
- **Drei Zeitarten, klar getrennt:**
  1. `anchor_at` – fachlicher Bezugspunkt des Dokuments (editierbar, Default = Erstellzeit).
  2. `created_at` / `updated_at` – technische Zeiten (nicht editierbar).
  3. `valid_from` in den Versionstabellen – ab wann ein Stand galt (Historie).
- Änderungen am Ankerzeitpunkt und am Titel werden selbst auch versioniert
  (`document_versions`), damit „wann wurde das Meeting umdatiert?“ beantwortbar bleibt.

## 5. Datenmodell (SQLite)

IDs sind **UUIDv7** als `TEXT` (zeitlich sortierbar, global eindeutig). Block-IDs kommen von BlockNote
und sind nur innerhalb eines Dokuments sicher eindeutig → Blöcke werden über
`(document_id, block_id)` adressiert.

```sql
-- Aktueller Stand ----------------------------------------------------------------

CREATE TABLE documents (
  id          TEXT PRIMARY KEY,           -- UUIDv7
  title       TEXT NOT NULL DEFAULT '',
  anchor_at   INTEGER NOT NULL,           -- ms UTC
  anchor_tz   TEXT NOT NULL,              -- IANA-Zone
  created_at  INTEGER NOT NULL,
  updated_at  INTEGER NOT NULL,
  deleted_at  INTEGER                     -- Soft Delete (Historie bleibt erhalten)
);
CREATE INDEX idx_documents_anchor ON documents(anchor_at) WHERE deleted_at IS NULL;

CREATE TABLE blocks (
  document_id TEXT NOT NULL REFERENCES documents(id),
  block_id    TEXT NOT NULL,              -- ID aus BlockNote
  type        TEXT NOT NULL,              -- 'paragraph', 'header', 'list', ...
  props       TEXT NOT NULL,              -- JSON (BlockNote block.props)
  content     TEXT,                       -- JSON (Inline-Content / TableContent; NULL z. B. bei Bildern)
  updated_at  INTEGER NOT NULL,
  PRIMARY KEY (document_id, block_id)
);

-- Struktur (Reihenfolge + Verschachtelung) eines Dokuments als ein JSON-Objekt:
-- Baum nur aus IDs: [{ "id": "...", "children": [ ... ] }, ...] in Dokument-Reihenfolge.
CREATE TABLE document_structure (
  document_id TEXT PRIMARY KEY REFERENCES documents(id),
  structure   TEXT NOT NULL,              -- JSON
  updated_at  INTEGER NOT NULL
);

-- Historie ---------------------------------------------------------------------

CREATE TABLE block_versions (
  version_id  INTEGER PRIMARY KEY,        -- monoton
  document_id TEXT NOT NULL,
  block_id    TEXT NOT NULL,
  op          TEXT NOT NULL CHECK (op IN ('create','update','delete')),
  type        TEXT,                       -- vollständiger Stand (Snapshot), kein Delta
  props       TEXT,
  content     TEXT,
  valid_from  INTEGER NOT NULL,           -- ms UTC
  last_edit   INTEGER NOT NULL            -- für das Zusammenfassen (Coalescing)
);
CREATE INDEX idx_bv_block ON block_versions(document_id, block_id, valid_from);
CREATE INDEX idx_bv_time  ON block_versions(valid_from);

CREATE TABLE structure_versions (
  version_id  INTEGER PRIMARY KEY,
  document_id TEXT NOT NULL,
  structure   TEXT NOT NULL,              -- JSON wie document_structure.structure
  valid_from  INTEGER NOT NULL,
  last_edit   INTEGER NOT NULL
);
CREATE INDEX idx_sv_doc ON structure_versions(document_id, valid_from);

CREATE TABLE document_versions (           -- Titel / Ankerzeit / Löschung
  version_id  INTEGER PRIMARY KEY,
  document_id TEXT NOT NULL,
  title       TEXT NOT NULL,
  anchor_at   INTEGER NOT NULL,
  anchor_tz   TEXT NOT NULL,
  deleted_at  INTEGER,
  valid_from  INTEGER NOT NULL
);

CREATE TABLE settings (                    -- einfache Schlüssel/Wert-Einstellungen
  key   TEXT PRIMARY KEY,
  value TEXT NOT NULL                       -- JSON
);

-- Abgeleitete Daten (bei jedem Speichern aus `blocks` neu berechnet) -------------

CREATE TABLE links (
  source_document_id TEXT NOT NULL,
  source_block_id    TEXT NOT NULL,
  target_document_id TEXT NOT NULL,
  PRIMARY KEY (source_document_id, source_block_id, target_document_id)
);
CREATE INDEX idx_links_target ON links(target_document_id);

CREATE TABLE tags (                       -- aus `tag`-Inline-Elementen abgeleitet
  document_id TEXT NOT NULL,
  block_id    TEXT NOT NULL,
  tag         TEXT NOT NULL,                -- normalisiert: klein, ohne '#'
  PRIMARY KEY (document_id, block_id, tag)
);
CREATE INDEX idx_tags_tag ON tags(tag);

CREATE TABLE tasks (                      -- aus `checkListItem`-Blöcken abgeleitet (Migration 0002)
  document_id TEXT NOT NULL,
  block_id    TEXT NOT NULL,
  checked     INTEGER NOT NULL,             -- props.checked
  text        TEXT NOT NULL,                -- Klartext des Blocks ohne Kinder
  checked_at  INTEGER,                      -- seit wann abgehakt; NULL wenn offen
  due_at      INTEGER,                      -- Fälligkeit (Migration 0003); ganztägig: Tagesbeginn
  due_all_day INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (document_id, block_id)
);
CREATE TABLE reminders_sent (              -- verschickte Erinnerungen (Migration 0004), nicht abgeleitet
  document_id TEXT NOT NULL,
  block_id    TEXT NOT NULL,
  due_at      INTEGER NOT NULL,
  sent_at     INTEGER NOT NULL,
  PRIMARY KEY (document_id, block_id, due_at)
);
CREATE INDEX idx_tasks_checked ON tasks(checked, checked_at);

CREATE VIRTUAL TABLE blocks_fts USING fts5(
  document_id UNINDEXED, block_id UNINDEXED, text,
  tokenize = 'unicode61 remove_diacritics 2'
);
```

### Warum Inhalt pro Block, Struktur pro Dokument?

Wäre die Position Teil jeder Block-Version, würde das Einfügen eines Absatzes oben eine neue
„move“-Version für **jeden** folgenden Block erzeugen – die Historie wäre voller Rauschen. Deshalb:

- **Inhalt** eines Blocks → `block_versions` (echte Block-Historie, wie gewünscht).
- **Reihenfolge/Verschachtelung** → ein kleines Strukturobjekt pro Dokument (nur IDs), das als
  Ganzes versioniert wird. Es ist auch bei großen Dokumenten nur wenige KB groß.

Snapshots statt Deltas: Jede Version enthält den vollen Block-Inhalt. Blöcke sind klein, das macht
die Rekonstruktion trivial und robust. (Kompression/Deltas sind eine spätere Optimierung, falls die
DB-Größe je relevant wird.)

## 6. Kernabläufe

### 6.1 Dokument anlegen (ein Klick)

`create_document()` → neue UUIDv7, `anchor_at = now`, `anchor_tz` = Systemzone, leerer Titel,
eine leere Struktur, erste `document_versions`-Zeile. Frontend navigiert direkt in den Editor,
Fokus im ersten Block.

### 6.1a Titel

Eigenes, optionales Titelfeld über dem Editor (`documents.title`, versioniert über
`document_versions`). Ist es leer, zeigen Timeline, Seitenleiste und `docLink`-Elemente die
formatierte Ankerzeit (z. B. „Do, 6. Dez. 14:32“). Der Titel gehört nicht zum BlockNote-Inhalt.

### 6.2 Speichern & Block-Diff

1. BlockNote meldet Änderungen über `editor.onChange`. Das Frontend **entprellt** (≈ 1 s nach der
   letzten Eingabe sowie beim Verlassen des Dokuments) und schickt den vollständigen Stand
   `editor.document` (Block-Baum) per `save_document(document_id, blocks)` an Rust.
   - BlockNote liefert über `getChanges()` zusätzlich typisierte Änderungen pro Block
     (`insert`/`delete`/`update`/`move`, mit Block-ID und `source` wie `local`/`paste`/`undo`).
     Diese nutzen wir **nicht als Quelle der Wahrheit**, sondern höchstens als Metadaten
     (z. B. „eingefügt per Paste“). Grund: Ein Diff in Rust gegen den gespeicherten Stand ist
     robust gegen verlorene Events, App-Abstürze und Editor-Updates.
2. Rust flacht den Baum ab (Inhalt pro Block + ID-Struktur) und in **einer Transaktion**:
   - Für jeden Block: Vergleich mit `blocks` (über `type`/`props`/`content`, JSON kanonisch serialisiert).
     - neu → `create`, geändert → `update`, fehlt → `delete`.
   - ID-Struktur (Reihenfolge + `children`) mit `document_structure` vergleichen.
   - `blocks`, `document_structure`, `links`, `blocks_fts` aktualisieren.
3. **Coalescing:** Ist die letzte Version desselben Blocks ein `update`/`create` mit
   `now - last_edit < 30 s`, wird **diese Zeile überschrieben** (`props`/`content`, `last_edit`),
   statt eine neue anzulegen. `valid_from` bleibt der Beginn der Bearbeitungsphase. Gleiches für die
   Struktur. Das Fenster (30 s) ist eine Einstellung.

### 6.3 Stand zum Zeitpunkt T rekonstruieren

1. Struktur: letzte `structure_versions`-Zeile mit `valid_from <= T`.
2. Für jede Block-ID darin: letzte `block_versions`-Zeile mit `valid_from <= T` und `op != 'delete'`.
3. Daraus den BlockNote-Block-Baum zusammensetzen → BlockNote mit `editable={false}` anzeigen.

Bekannte Unschärfe: Durch Coalescing sind Zwischenstände innerhalb eines 30-s-Fensters nicht
abrufbar. Das ist gewollt.

Historienpunkte (für den Regler) sind die `last_edit`-Zeitpunkte aller Versionen; Punkte, die mitten
in einer anderen (zusammengefassten) Bearbeitungsphase liegen, entfallen, weil die Rekonstruktion
dort ohnehin schon das Ende dieser Phase zeigt. Ein `delete` wird nie zusammengefasst; folgt danach
wieder eine Version derselben ID (BlockNote-Undo, siehe `docs/spikes/blocknote-ids.md`), wird sie als
neues `create` geführt.

Beim Anzeigen eines früheren Stands vergleicht das Frontend mit dem Stand davor:
`changedBlockIds` markiert neue/geänderte Blöcke, `withRemovedBlocks` (`src/lib/blocks.ts`) setzt
die in diesem Schritt entfernten Blöcke als „Geister“ an ihre alte Stelle (hinter den letzten noch
vorhandenen Vorgänger unter demselben Elternblock; verschobene Kinder werden nicht verdoppelt).
Das betrifft nur die Anzeige; „Diesen Stand wiederherstellen“ arbeitet weiter auf dem Backend-Stand.

### 6.3a Historie pro Block

`block_history(dokument, block)` liefert alle `block_versions`-Zeilen eines Blocks, älteste zuerst,
jeweils als Block ohne Kinder (Kinder haben ihre eigene Historie) mit `at` (= `valid_from`),
`until` (= `last_edit`) und `deleted`. Die Oberfläche (Uhr im Seitenmenü eines Blocks oder
`Strg/⌘ + Umschalt + H`) zeigt sie neueste zuerst mit einem Wort-Diff zur Fassung davor
(`src/lib/diff.ts`, längste gemeinsame Teilfolge über Wörter; bei sehr langen Blöcken nur
„alt raus, neu rein“).

`restore_block(dokument, version_id)` setzt Typ, Eigenschaften und Inhalt des Blocks auf die
Fassung zurück; Kinder und Position bleiben. Es läuft über `save_document`, aber **ohne
Zusammenfassen**: Sonst überschriebe ein Zurücksetzen innerhalb von 30 s nach dem letzten Tippen
genau diese letzte Fassung, und sie wäre aus der Historie verschwunden. Vor dem Öffnen und vor dem
Zurücksetzen speichert der Editor ausstehende Änderungen; danach wird er neu geladen und springt zum
Block. Gelöschte Blöcke lassen sich so nicht zurückholen (sie haben keinen Ort mehr im Editor),
dafür bleibt die Historie des ganzen Dokuments.

### 6.4 Zeitlicher Kontext (Seitenleiste)

Drei Abschnitte, alle aus Indizes beantwortbar:

1. **Zeitlich nah:** Dokumente mit `anchor_at` im Fenster ±N, sortiert nach
   `|anchor_at − mein anchor_at|`. N ist über einen **Regler** in der Seitenleiste einstellbar, in
   Stufen: ±1 h · ±3 h · ±12 h · ±1 Tag · ±3 Tage · ±1 Woche · ±1 Monat. Default ±12 h. Die gewählte
   Stufe wird global gespeichert (Tabelle `settings`), nicht pro Dokument.
2. **Gleichzeitig bearbeitet:** Dokumente, die `block_versions` mit `valid_from` innerhalb der
   Bearbeitungszeiträume des aktuellen Dokuments haben („woran habe ich parallel gearbeitet?“).
   Dieser Kontext fällt aus der Block-Historie quasi gratis ab.
3. **Backlinks:** `links WHERE target_document_id = ?`.

### 6.4a Zwei Dokumente nebeneinander

Reine Frontend-Sache, das Backend weiß davon nichts. Die Route eines Dokuments trägt optional ein
zweites (`{ view: 'doc', id, side }`). Dann rendert `App` zwei `DocumentView`s nebeneinander. Das
zweite hat eine eigene Kopfzeile (Tauschen, Allein öffnen, Schließen) statt „Löschen“, und
die Kontext-Seitenleiste fällt in dieser Zeit weg, weil drei Spalten zu schmal würden.

- **Nie dasselbe Dokument zweimal:** Zwei Editoren desselben Dokuments würden sich beim Speichern
  gegenseitig überschreiben. `openSide` lehnt das Hauptdokument ab. Wird das zweite Dokument zum
  Hauptdokument (Link, Palette, „Allein öffnen“), schließt sich die zweite Spalte.
- **Navigation:** Wechselt das Hauptdokument (Dokument-Link, Palette), bleibt das zweite offen.
  Timeline, Aufgaben und Papierkorb heben die Teilung auf. Jede Änderung der Teilung ist ein
  eigener Eintrag im Verlauf, `Strg/⌘ + [` stellt sie wieder her.
- **Speichern:** Jeder Editor speichert für sich und meldet sich bei `pendingSaves` an. Beim
  Tauschen werden beide neu aufgebaut und speichern beim Abbauen.
- **Eindeutige IDs:** Titel-, Ankerzeit-, Fälligkeits- und Historienfeld holen ihre `id` über
  `useId`, damit Labels in beiden Spalten das richtige Feld treffen.

### 6.5 Links zwischen Dokumenten

- Eigener **Inline-Content-Typ `docLink`** (BlockNote `createReactInlineContentSpec`,
  `content: "none"`, `props: { documentId }`), analog zum offiziellen Mentions-Beispiel.
  Angezeigt wird der **aktuelle Titel** des Ziels (live aufgelöst), gespeichert nur die ID – so
  brechen Links bei Umbenennung nicht.
- Einfügen über ein **Vorschlagsmenü** (`SuggestionMenuController`) mit Trigger `@` (ggf. zusätzlich
  `[[`), das Dokumente per Titel-Suche **und** zeitlicher Nähe vorschlägt.
- Beim Speichern sammelt Rust alle `docLink`-Elemente aus `content` → Tabelle `links`.
- Normale Web-Links bleiben BlockNotes eingebaute `link`-Inline-Elemente (`href`).

### 6.5a Tags

- Eigener **Inline-Content-Typ `tag`** (`props: { name }`), gleiche Technik wie `docLink`. Eingabe
  über ein Vorschlagsmenü mit Trigger `#`, das vorhandene Tags vorschlägt oder ein neues anlegt.
- Beim Speichern sammelt Rust alle `tag`-Elemente → Tabelle `tags` (pro Block). Da Tags im
  Block-Inhalt stehen, ist über `block_versions` nachvollziehbar, **wann** ein Tag gesetzt wurde.
- Normalisierung: Kleinschreibung, Unicode-NFC, kein `#`; Anzeige in der ursprünglichen Schreibweise
  des Inline-Elements.
- Kontext: In der Seitenleiste werden zeitlich nahe Dokumente mit gemeinsamem Tag hervorgehoben;
  zusätzlich eine Tag-Ansicht = Timeline gefiltert auf ein Tag.

### 6.5b Löschen

- **Papierkorb (Soft Delete):** `documents.deleted_at` wird gesetzt (und in `document_versions`
  versioniert). Das Dokument verschwindet aus Timeline, Kontext, Suche und Vorschlagsmenüs; Links
  darauf werden als „gelöscht“ angezeigt. Wiederherstellen setzt `deleted_at` zurück.
- **Endgültig löschen** (einzeln im Papierkorb oder „Papierkorb leeren“, mit Bestätigung):
  in einer Transaktion alle Zeilen des Dokuments aus `documents`, `blocks`, `document_structure`,
  `block_versions`, `structure_versions`, `document_versions`, `links` (als Quelle), `tags`,
  `blocks_fts` entfernen. Eingehende `links` bleiben als „Ziel existiert nicht mehr“ sichtbar.
- Danach `PRAGMA secure_delete = ON` (dauerhaft gesetzt) **und** `VACUUM`, damit die Inhalte auch
  physisch aus der Datei und dem WAL verschwinden. Hinweis an den Nutzer: Backups/Kopien der
  DB-Datei sind davon nicht betroffen.
- Kein automatisches Leeren des Papierkorbs in v1.

### 6.5c Aufgaben

- **Eine Aufgabe ist ein Block**, und zwar BlockNotes eingebauter Checklisten-Block
  (`checkListItem`, `props.checked`). Es gibt kein eigenes Aufgabenobjekt. Damit funktionieren
  Historie, Kontext-Seitenleiste, Suche, Export und Papierkorb ohne Zusatzarbeit, und eine Aufgabe
  steht immer dort, wo sie entstanden ist.
- Beim Speichern leitet Rust daraus die Tabelle `tasks` ab, genau wie `links` und `tags`.
  `checked_at` wird beim Abhaken auf den Speicherzeitpunkt gesetzt und bleibt bei späteren
  Textänderungen erhalten; wird die Aufgabe wieder geöffnet, fällt es weg. Wegen des
  Zusammenfassens (6.2) ist der Zeitpunkt auf etwa 30 s genau.
- Bestehende Datenbanken übernimmt die Migration `0003_tasks.sql` (nach `0002_people.sql`): Text aus `blocks_fts`, als
  `checked_at` mangels besserer Angabe `blocks.updated_at`.
- `list_tasks`: offene Aufgaben nach Ankerzeit des Dokuments (neueste zuerst), innerhalb eines
  Dokuments in Dokument-Reihenfolge (aus `document_structure`); danach höchstens 100 erledigte,
  zuletzt abgehakte zuerst. Dokumente im Papierkorb fehlen.
- `set_task_checked` ändert `props.checked` im gespeicherten Stand und ruft `save_document` auf.
  Abhaken aus der Aufgabenliste ist damit eine normale Bearbeitung mit Historie.
- **Fälligkeit** ist ein eigener Inline-Content-Typ `due` (`props: { at, allDay, tz }`) im Text
  der Aufgabe, gebaut wie `tag`. `at` in ms UTC, bei `allDay` der Beginn des lokalen Tags; `tz`
  ist die Zone, in der die Fälligkeit gemeint ist (für den Export). Rust leitet daraus
  `tasks.due_at`/`due_all_day` ab; stehen mehrere `due` im Block, gilt die früheste. Ein `due` in
  einem normalen Absatz wird angezeigt, macht ihn aber nicht zur Aufgabe.
  - Eingabe über das Slash-Menü („Fälligkeit“), nicht über ein eigenes Auslösezeichen: BlockNote
    öffnet ein Vorschlagsmenü bei jedem Vorkommen des Zeichens, und mit `!` würde „Achtung!“ plus
    Enter ein Datum einfügen.
  - Die Texteingabe nutzt denselben Parser wie die Ankerzeit, aber in die Zukunft gerichtet
    (`parseDue`: „Fr“ = nächster Freitag, „3.1.“ = nächster 3. Januar, „nächste Woche“ = Montag).
    Ohne Uhrzeit ist die Fälligkeit ganztägig und gilt erst ab dem Folgetag als überfällig.
  - `set_task_due` ersetzt alle `due`-Elemente des Blocks durch eines am Ende (oder entfernt sie)
    und speichert über `save_document`, also mit Historie.
  - Fälligkeiten erscheinen **nicht in der Timeline**: Die Timeline ordnet nach Ankerzeit (wann
    etwas war), Fälligkeit ist eine zweite, in die Zukunft gerichtete Zeitachse. Sie stehen in der
    Aufgabenansicht und als Chip im Dokument.
  - Markdown-Export: `📅 JJJJ-MM-TT`, mit Uhrzeit `📅 JJJJ-MM-TT HH:MM` (Schreibweise des
    Obsidian-Plugins „Tasks“, das nur das Datum auswertet).
- **An Dokumentkarten:** `DocumentMeta` trägt `openTasks`, `nextDueAt` und `nextDueAllDay`
  (Unterabfragen auf `tasks` in `META_COLS`, über den Primärschlüssel nach `document_id`
  indiziert). Timeline und Seitenleiste zeigen daraus „☐ 2 · gestern“, rot bei Überfälligem.
  Im JSON-Export stehen die Felder mit; sie sind abgeleitet und werden beim Lesen ignoriert bzw.
  mit Standardwerten ergänzt.
- **Sprung zur Aufgabe:** Die Route ins Dokument kann einen Block tragen (`block`); der Editor
  setzt den Cursor an dessen Ende, scrollt ihn in die Mitte und lässt ihn 2,5 s aufleuchten.
- **Erinnerungen** (nur Desktop, `src-tauri/src/reminders.rs`): Ein Thread fragt alle 30 s
  `Store::pending_reminders` nach offenen Aufgaben, deren Erinnerungszeit erreicht ist: die
  Fälligkeit, bei ganztägigen die eingestellte Uhrzeit (Standard 9:00) an diesem Tag. Verschickte
  Erinnerungen stehen in `reminders_sent` (Migration 0004), Schlüssel ist Dokument, Block **und**
  Fälligkeit; eine geänderte Fälligkeit erinnert also erneut. Die Tabelle ist nicht abgeleitet und
  übersteht deshalb das Neuschreiben von `tasks` beim Speichern.
  - Mehrere fällige Aufgaben auf einmal (etwa nach dem Start der App) ergeben **eine**
    Sammelmeldung („5 Aufgaben fällig“, die ersten drei mit Namen).
  - Gemerkt wird vor dem Zeigen: lieber eine verlorene Meldung als dieselbe alle 30 s.
  - Meldungen über `tauri-plugin-notification` (2.8.1). Ein Klick (`tap`) holt das Fenster nach
    vorn und schickt `open-tasks` an das Frontend, das die Aufgabenansicht öffnet.
  - Einstellungen in `settings` unter `reminders`: `{ enabled, allDayTime: "HH:MM" }`, Standard an.
  - Wirkt nur, solange die App läuft (auch versteckt im Hintergrund).
- Bewusst **nicht** in v1: Prioritäten, Wiederholungen, „Später erinnern“.

### 6.6 Suche

FTS5 über den Klartext der Blöcke (aus BlockNotes `text`-Elementen extrahiert, Tags als `#tag`)
plus den Titel (eigene Zeile mit `block_id = ''`). Suchwörter werden als Präfix gesucht; mehrere
Wörter müssen derzeit **im selben Block** (bzw. im Titel) vorkommen – bewusste Vereinfachung für v1. Ergebnisse werden standardmäßig **nach Ankerzeit** gruppiert/sortiert, nicht nur nach
Relevanz.
Der Auszug (`snippet()`) markiert Treffer mit den Steuerzeichen U+0002/U+0003. Die sind nicht von
Eingaben zu verwechseln, anders als `[`/`]`. Das Frontend macht daraus `<mark>`.

### 6.7 Export (v1)

- **JSON (verlustfrei):** ein Ordner bzw. ZIP mit einer Datei pro Dokument (Metadaten, aktueller
  Block-Baum) plus optional der vollständigen Historie (`block_versions`, `structure_versions`,
  `document_versions`). Dient als Ausstiegspfad; das Format ist für einen Re-Import ausgelegt,
  ein Import ist aber **nicht gebaut** (OFFENE_PUNKTE.md, F7). Der Export ist deshalb **kein
  Backup**: Wiederhergestellt wurde daraus nie etwas. Backups siehe 6.11.
- **Markdown (verlustbehaftet, lesbar):** eine `.md`-Datei pro Dokument, Dateiname
  `YYYY-MM-DD_HHmm_<titel>.md` (nach Ankerzeit sortierbar), YAML-Frontmatter mit `id`, `title`,
  `anchor_at` (ISO 8601 mit Offset), `anchor_tz`, `tags`. Inhalt über BlockNotes
  `blocksToMarkdownLossy`; vorher werden `docLink` → `[[Titel]]` und `tag` → `#tag` umgesetzt.
  Damit ist der Export in Obsidian u. ä. nutzbar.
- **Anhänge (seit 13.12.2026):** Rust sucht in JSON (samt Historie) und Markdown alle Verweise
  `attachment:<sha256>` und kopiert diese Dateien nach `anhaenge/<sha256>.<endung>`. Im Markdown
  wird der Verweis zu `../anhaenge/<sha256>.<endung>`; im JSON bleibt `attachment:<sha256>`
  stehen, der Dateiname im Ordner ergibt sich daraus. Eigene Blöcke (`pdf`, `textFile`) gehen als
  `file`-Block in BlockNotes Markdown, damit der Verweis `[Name](…)` erhalten bleibt. Dokumente im
  Papierkorb werden nicht exportiert, ihre Anhänge daher auch nicht.
- Export läuft in Rust (Dateien schreiben, ZIP); die Markdown-Umwandlung selbst passiert im
  Frontend, weil sie BlockNote braucht, und wird an Rust übergeben.
- Kein PDF/DOCX in v1 (die BlockNote-Exporter dafür sind `xl-*`/GPL).
- **Umsetzung (Phase 3), Abweichungen vom Plan:**
  - Ordner statt ZIP: `<Zielordner>/context-export-JJJJ-MM-TT_HHmm/{json,markdown}/`. Existiert er
    schon, wird `-2`, `-3` … angehängt; es wird nichts überschrieben.
  - Zielordner (F4): Vor jedem Export öffnet das Backend selbst den nativen Ordnerdialog
    (`choose_export_dir`, Tauri-Dialog-Plugin, als `async`-Kommando, damit er nicht den
    Hauptthread blockiert). Er beginnt im zuletzt gewählten Ordner; die Wahl steht in `settings`
    unter `exportDir`. `export_all` schreibt immer dorthin, ohne Wahl (oder wenn der Ordner
    nicht mehr existiert) in Downloads, sonst „Dokumente“, sonst Home. Ein Pfad aus der
    Webansicht wird nie angenommen: `set_setting` lehnt `exportDir` ab, und der Dialog braucht
    keine JS-Rechte (`capabilities` unverändert).
  - Die JSON-Dateien enthalten **immer** die vollständige Historie (Format 1: Dokument + `history`
    mit `blockVersions`, `structureVersions`, `documentVersions`). Exportiert werden nur
    Dokumente außerhalb des Papierkorbs.
  - Dateinamen und `anchor_at` richten sich nach der **Zeitzone der Ankerzeit**, nicht nach der
    lokalen. Doppelte Namen (ohne Rücksicht auf Groß-/Kleinschreibung) bekommen `_2`, `_3` ….
  - `docLink` wird zu `[[Dateiname|Titel]]`, also zum Obsidian-Wikilink auf die exportierte Datei.
    Ein bloßes `[[Titel]]` würde wegen des Datumspräfixes im Dateinamen nicht aufgelöst. Links auf
    gelöschte Dokumente werden zu „(gelöschtes Dokument)“.
  - Rust prüft die Datei- und Ordnernamen (keine Pfadtrenner, keine unter Windows verbotenen
    Zeichen) und schreibt erst, wenn alle gültig sind.
  - Bekannter Verlust: BlockNotes Markdown-Export rückt verschachtelte Kindblöcke nicht ein
    (getestet mit BlockNote 0.57.1). Das JSON ist davon nicht betroffen.

### 6.8 Hintergrundbetrieb, Tray und Beenden

**Autostart** (`src-tauri/src/autostart.rs`): optional über `tauri-plugin-autostart`; der Eintrag
startet die App mit `--autostart`, dann bleibt das (in `tauri.conf.json` unsichtbar angelegte)
Fenster versteckt. Ein vorhandener Eintrag wird bei jedem Start außerhalb der
Entwicklungsversion auf die aktuelle Programmdatei aktualisiert. Details in OFFENE_PUNKTE.md, 4b.


Damit die systemweite Schnellnotiz auch bei geschlossenem Fenster wirkt, läuft die App weiter.
Umsetzung in `src-tauri/src/background.rs`:

- **Schließen** (`WindowEvent::CloseRequested`, abgefangen mit `prevent_close`): Ist
  `runInBackground` an (Standard), wird das Fenster nur versteckt. Beim allerersten Schließen fragt
  das Frontend einmal nach (`background-ask`): „Im Hintergrund weiterlaufen“, „Beenden“ oder
  „Abbrechen“. Die Antwort steht in den Einstellungen (`runInBackground`, `backgroundAsked`). Kommt
  ein zweites Schließen, solange die Frage offen ist, wird versteckt, ohne sie als beantwortet zu
  merken (Schutz gegen ein hängendes Frontend). Ist die Einstellung aus, beendet Schließen die App.
- **Beenden** (Tray-Menü, `Strg/⌘ + Q`, Befehlspalette, Schließen bei abgeschalteter Einstellung)
  läuft immer über `request_quit`: Rust meldet `quit-requested`, das Frontend schreibt alle
  ausstehenden Änderungen (Editor speichert sonst erst nach 800 ms, Titel nach 500 ms;
  `src/lib/pendingSaves.ts`) und ruft dann `quit_app`. Antwortet es nicht, beendet ein Zeitgeber
  nach 3 s. Ein zweites Beenden in dieser Zeit beendet sofort.
- **macOS:** Das Standardmenü von Tauri beendet mit ⌘Q über `terminate:` sofort, ohne
  `ExitRequested` (im Quellcode von tao 0.38 nachgesehen: `applicationWillTerminate` →
  `LoopDestroyed`). Deshalb ersetzt ein eigener Eintrag „Weile beenden“ mit ⌘Q den letzten
  Eintrag des App-Menüs. Der Klick aufs Dock-Symbol (`RunEvent::Reopen`) holt das Fenster zurück.
  Das Dock-Symbol bleibt immer sichtbar (Activation Policy unverändert).
- **Tray-Symbol** (Tauri-Feature `tray-icon`) mit Menü „Weile öffnen“, „Neue Notiz“, „Beenden“.
  Windows: Linksklick öffnet das Fenster, Rechtsklick das Menü. macOS: Menü bei Klick. Linux:
  nur das Menü, weil Tauri dort keine Klick-Ereignisse meldet („Linux: Unsupported“, Tauri-Leitfaden
  *System Tray*). Fehlt unter Linux die AppIndicator-Bibliothek, bricht `libappindicator-sys` mit
  einem Panic ab; der wird abgefangen, die App läuft ohne Tray weiter.
- **Einzelinstanz** (`tauri-plugin-single-instance`, als erstes Plugin registriert): Ein zweiter
  Start holt das vorhandene Fenster nach vorn, statt einen zweiten Prozess auf derselben
  Datenbank zu starten. Unter Linux läuft das über D-Bus; Snap/Flatpak bräuchten zusätzliche
  Freigaben (Plugin-Doku).

### 6.9 Zugang für KI-Agenten (MCP)

Agenten (z. B. Claude Code) greifen über das Model Context Protocol auf die Notizen zu. Crate
`crates/context-mcp` (ohne Tauri, mit `cargo test` geprüft), eingebunden in `src-tauri/src/agent.rs`.

- **Transport: Streamable HTTP im App-Prozess** statt eines eigenen stdio-Programms. Entschieden,
  weil die App ohnehin im Hintergrund läuft und so der `Store` (jetzt `Arc<Mutex<Store>>`) mit der
  Oberfläche geteilt wird: keine zweite Verbindung auf dieselbe Datei, und Änderungen eines
  Agenten kann die App sofort melden (`documents-changed` → Timeline lädt neu). Preis: Ohne
  laufende App kein Zugang. Bibliothek: `rmcp` 3.12 (offizielles Rust-SDK), mit `axum`.
- **Standardmäßig aus.** Einstellungen `agentAccess`, `agentAllowWrite`, `agentPort` (Standard
  47321, nur in der Datenbank änderbar), `agentToken` (32 Zufallsbyte, beim ersten Einschalten
  erzeugt, „Neu erzeugen“ startet den Server neu).
- **Schutz:** Bindung an `127.0.0.1`; `Host`-Prüfung von rmcp (nur Loopback-Namen, gegen
  DNS-Rebinding); jede Anfrage mit `Origin`-Header wird abgewiesen (Webseiten im Browser);
  Bearer-Token, Vergleich in konstanter Zeit. Das Token liegt im Klartext in `settings` – wer die
  Datenbankdatei lesen kann, kann ohnehin alle Notizen lesen.
- **Werkzeuge** (Ausgabe als Markdown, Zeiten als ISO 8601 ein, lesbar mit Zone aus):
  `search_notes`, `list_notes`, `read_note` (optional `at` = früherer Stand), `context_around`
  (zu einem Dokument: `near`, `parallel`, `backlinks`; zu einem Zeitpunkt: Dokumente im Fenster
  nach Abstand), `note_history`, `create_note`, dazu für Personen (6.10) `search_people`,
  `read_person`, `create_person`. Links erscheinen als `[[Titel]](context:ID)`, Erwähnungen als
  `[@Name](person:ID)`.
- **Schreiben nur als Anlegen.** `save_document` ersetzt immer den ganzen Stand; ein offener Editor
  würde eine Änderung des Agenten beim nächsten Speichern wieder entfernen. Neue Dokumente kann
  der Editor nicht überschreiben. Bearbeiten bestehender Dokumente bräuchte eine Versionsprüfung
  und ein Nachladen im Editor (siehe OFFENE_PUNKTE.md, F13).
- **`#privat`:** Dokumente mit diesem Tag sind für Agenten unsichtbar (Listen, Suche, Kontext,
  Lesen, Linktitel). Papierkorb ebenso.
- **Markdown → Blöcke** beim Anlegen: Zeilenformate (Überschrift 1–6, Listen mit Einrückung,
  Aufgaben, Zitat, Code) und `#tag`; Fettdruck u. ä. bleibt als Text stehen. Neue Blöcke tragen die
  Standard-Props von BlockNote, damit das erste Öffnen keinen Bearbeitungsstand erzeugt.

### 6.10 Personen (Dezember 2026)

Entschieden am 09.12.2026: Personen sind **mit Notizen verknüpft**, **Firma und Abteilung sind
Textfelder** an der Person (mit Vorschlägen aus vorhandenen Werten, keine eigenen Firmen-Einträge),
Änderungen werden **mit Historie** gespeichert, dazu Adresse, Geburtstag, Web-Links, eine
Freitext-Notiz und **vCard-Import/-Export**.

- **Tabellen** (Migration `0002_people.sql`): `people` (Angaben als JSON in `data`, daneben
  abgeleitete Spalten `display_name`, `sort_key`, `company`, `department`, `search_text`; Papierkorb
  über `deleted_at`), `person_versions` (vollständiger Stand je Fassung, zusammengefasst wie
  `document_versions`), `mentions` (abgeleitet pro Block, wie `links`/`tags`).
- **Angaben** (`PersonData`): Anrede/Titel, Vor-, Nachname, Spitzname, Firma, Abteilung, Position,
  beliebig viele E-Mails, Telefonnummern, Adressen und Web-Links (je mit Bezeichnung), Geburtstag
  (`JJJJ-MM-TT` oder `--MM-TT` ohne Jahr), Notiz. Rust bereinigt beim Speichern (Leerzeichen am
  Rand, leere Listeneinträge weg) und lehnt ungültige Geburtstage ab.
- **Erwähnung im Text:** Inline-Element `personMention` (`props: { personId }`), eingefügt über
  dasselbe `@`-Menü wie Dokument-Links (Gruppen „Personen“ und „Dokumente“, dazu „Neue Person …
  anlegen“). Gespeichert wird nur die ID, angezeigt der aktuelle Name.
- **Name im Text:** Beim Speichern setzt Rust `@Name` in Textanfang und Suchindex. Ändert sich der
  Anzeigename (oder landet die Person im Papierkorb), werden Textanfang und Suchindex aller
  erwähnenden Dokumente nachgezogen (`reindex_mentions`). So findet die Suche Notizen auch über den
  Namen der Person.
- **Kontext:** Seitenleiste im Dokument mit Abschnitt „Personen“; bei „Zeitlich nah“ werden
  gemeinsam erwähnte Personen wie gemeinsame Tags genannt. Die Personenseite zeigt alle Notizen mit
  der Person (nach Ankerzeit) und den Verlauf.
- **Stand zur Ankerzeit:** `document_people` liefert zu jeder erwähnten Person zusätzlich den Stand
  zur Ankerzeit des Dokuments (`person_at`). Weichen Firma/Abteilung/Position ab, zeigt die
  Seitenleiste „damals: …“. **Einschränkung:** Maßgeblich ist der Zeitpunkt der *Bearbeitung* in
  Weile, nicht der fachliche Zeitpunkt des Wechsels (keine bitemporale Historie). Wer einen
  Abteilungswechsel erst Wochen später einträgt, sieht für Notizen dazwischen den alten Stand.
  War die Person zur Ankerzeit noch nicht erfasst, gibt es kein „damals“.
- **Suche:** Personenliste und Befehlspalette suchen in `search_text` (alle Wörter, Groß-/
  Kleinschreibung und gängige Umlaute/Akzente gefaltet, Telefonnummern auch als reine Ziffern).
  Sortiert wird nach Nachname, Vorname (ebenfalls gefaltet: „Öztürk“ steht bei O).
- **Papierkorb:** wie bei Dokumenten; endgültiges Löschen entfernt Person und Historie (mit
  `VACUUM`). Erwähnungen in Dokumenten bleiben und erscheinen als „gelöschte Person“.
- **vCard** (`src/lib/vcard.ts`): Abweichung vom Grundsatz „Logik in Rust“. Lesen und Schreiben
  passiert im Frontend, damit es in Desktop-App und Browser-Vorschau gleich funktioniert und mit
  Vitest geprüft ist. Rust übernimmt die Duplikatprüfung beim Import (`import_people`: gleicher
  Vor- und Nachname, gefaltet, oder gemeinsame E-Mail, auch innerhalb einer Datei; alles in einer
  Transaktion) und schreibt die Datei (`save_download`).
  - Lesen: vCard 2.1, 3.0, 4.0; gefaltete Zeilen, Escaping, Quoted-Printable (2.1), Typen mit und
    ohne `TYPE=`, Apple-Bezeichnungen (`itemN.X-ABLabel`), `ORG` → Firma + Abteilung(en),
    `ROLE` als Ersatz für `TITLE`, `BDAY` in mehreren Schreibweisen. Fotos und Kategorien werden
    übergangen.
  - Schreiben: vCard 3.0 (verbreiteter als 4.0), Zeilen nach 75 Bytes gefaltet, eigene
    Bezeichnungen als `X-ABLabel`, Geburtstag ohne Jahr als
    `BDAY;X-APPLE-OMIT-YEAR=1604:1604-MM-TT` (Apple-Konvention, nicht standardisiert).
- **Export:** Der Gesamtexport schreibt zusätzlich `json/personen/<id>.json` (mit Historie) und
  `personen.vcf`; im Markdown werden Erwähnungen zu `@Name`, das Frontmatter bekommt `people`.
- **KI-Agenten (MCP, 6.9):** `crates/context-mcp/src/people.rs`.
  - In `read_note` erscheint eine Erwähnung als `[@Name](person:ID)` (Person im Papierkorb:
    `@(gelöschte Person)`). `create_note` macht daraus wieder eine Erwähnung, wenn die ID zu einer
    vorhandenen Person gehört, sonst bleibt `@Name` als Text. `context_around` nennt gemeinsam
    erwähnte Personen.
  - `search_people` (ohne Suchwort: alle, dazu die Firmen mit Anzahl), `read_person` (Rolle,
    Notizen mit der Person ohne `#privat`, Wechsel von Firma/Abteilung/Position im Verlauf, mit
    `at` der Stand zu einem Zeitpunkt), `create_person` (nur mit Schreibrecht, dieselbe
    Duplikatprüfung wie der vCard-Import).
  - **Kontaktdaten sind eine eigene Freigabe** (`agentPeopleDetails`, standardmäßig aus):
    E-Mail, Telefon, Adresse, Web, Geburtstag und Notiz sind Daten Dritter, die mit dem Lesen an
    den Anbieter des Sprachmodells gehen. Name, Firma, Abteilung und Position sieht ein Agent
    immer; die Namen stehen ohnehin in den Notizen. Ohne Freigabe sucht `search_people` nur in
    diesen Feldern, damit sich z. B. eine Telefonnummer nicht über Treffer erraten lässt.
  - **Nur Anlegen, kein Ändern** – aus demselben Grund wie bei Dokumenten: Die offene
    Personenseite speichert ihren ganzen Stand und würde eine Änderung des Agenten beim nächsten
    Tippen überschreiben (OFFENE_PUNKTE.md, F20).

### 6.11 Speicherort, Backups und Anhänge (Entscheidung 10.12.2026, umgesetzt 13.12.2026)

Ausgangslage: Alles liegt in `context.db` (+ `-wal`, `-shm`) im App-Datenverzeichnis
(`io.github.pwoehrl.context`). Es gibt keine automatische Sicherung, und der JSON-Export lässt
sich nicht zurückspielen (6.7). Das größte reale Risiko ist Datenverlust, nicht Datendiebstahl.

**Reihenfolge:** (1) Backups mit Wiederherstellung → (2) wählbarer Bibliotheksordner →
(3) Anhänge. Erst das Sicherheitsnetz, dann Umzug und neue Datenarten.

#### Bibliotheksordner statt Datenbankdatei (umgesetzt 13.12.2026, F22)

**Stand der Umsetzung** (`crates/context-core/src/library.rs`, `src-tauri/src/library.rs`,
`src/views/LibraryView.tsx`), mit den Entscheidungen vom 13.12.:
- Ansicht „Speicherort“ („…“-Menü, Befehlspalette): Pfad, „Im Finder/Explorer zeigen“, Warnung bei
  Sync-Ordnern, „Verschieben …“, „Andere Bibliothek öffnen …“, „Bibliothek im Standardordner öffnen“.
- **Verschieben** nur in einen leeren Ordner (Systemdateien wie `.DS_Store` zählen nicht): Backup
  „vor Umzug“, dann `VACUUM INTO` + Prüfung, Anhänge und Backups kopieren, Store im geteilten
  Mutex austauschen (Oberfläche und MCP arbeiten ohne Neustart weiter), `location.json` mit
  `previous`. Der Store bleibt während der Kopie gesperrt, damit nichts verloren geht. Der alte
  Ordner bleibt; die Ansicht bietet „Alten Ordner löschen …“ an (nur Datenbank samt WAL, Sperre,
  `attachments/`, `backups/`; fremde Dateien bleiben).
- **Vorhandene Bibliothek öffnen:** gründlich geprüft (`integrity_check`, context-Datenbank, nicht
  neuer), vorher Backup der aktuellen; die bisherige bleibt unverändert.
- **Sperrdatei** `context.lock` (Rechnername, PID, Zeit). Eine Sperre dieses Rechners zählt nicht
  (es läuft nur eine Instanz). Fremde Sperre: beim Start Dialog „Trotzdem öffnen / Anderen Ort
  wählen … / Beenden“, beim Wechseln Rückfrage in der Ansicht. Freigegeben beim Beenden.
- **Ort nicht erreichbar** (gewählter Ordner ohne `context.db`): Dialog „Erneut versuchen / Anderen
  Ort wählen … / Beenden“ in einem eigenen Thread; die Oberfläche lädt nach der Klärung neu. Der
  Standardordner ohne Datenbank gilt als erste Nutzung.
- Rechnername über `COMPUTERNAME` bzw. das Programm `hostname`.


Der Nutzer wählt einen **Ordner**, nicht eine Datei (wie ein Obsidian-Vault oder ein
Lightroom-Katalog). Grund: Sobald Anhänge kommen, gehören Datenbank und Dateien zusammen.
Bauten wir jetzt „Datei wählen“, müssten wir es mit den Anhängen ein zweites Mal bauen.

```
<Bibliothek>/
├─ context.db              Notizen, Historie, Personen, Metadaten der Anhänge
├─ attachments/            unveränderliche Dateien, Name = SHA-256 (ab Schritt 3)
│  └─ 3f/3fa9…e1.pdf
└─ backups/                Standardziel der Backups, verlegbar
```

- **Wo die Wahl steht:** in einer kleinen Datei (`location.json`) im Konfigurationsordner der
  App, nicht in der Datenbank (die man ohne den Pfad nicht findet). Fehlt sie, gilt der heutige
  Pfad; bestehende Installationen ändern sich nicht.
- **Verschieben:** Kopie über die Backup-API, `PRAGMA integrity_check` auf der Kopie, dann
  umschalten. Der alte Ordner bleibt, bis der neue einmal erfolgreich geöffnet wurde. Vorher
  läuft ein Backup.
- **Vorhandene Bibliothek öffnen:** prüfen, dass es eine context-Datenbank ist; vor einer
  Migration ein Backup.
- **Ort nicht erreichbar** (Platte abgezogen, Netz weg): Dialog „Erneut versuchen / Anderen
  Ort wählen / Beenden“. **Nie still eine neue, leere Datenbank anlegen** – sonst wirkt alles
  verloren, und es wird in die falsche Datei weitergeschrieben.
- **Sync- und Netzwerkordner:** Pfade von Dropbox, iCloud Drive (`Mobile Documents`), OneDrive
  und Google Drive erkennen und deutlich warnen, aber nicht verbieten. Begründung:
  - WAL funktioniert laut SQLite nicht über Netzwerkdateisysteme, weil alle Prozesse
    gemeinsamen Speicher brauchen (wal.html).
  - Wird die Datenbankdatei von ihrer WAL-Datei getrennt, können bestätigte Transaktionen
    verloren gehen oder die Datei kaputtgehen (wal.html, Abschnitt 4; howtocorrupt.html 1.4).
  - Sync-Dienste übertragen `context.db`, `-wal` und `-shm` einzeln und zeitversetzt. Dass das
    genau diese Trennung bewirkt, ist **unsere Schlussfolgerung**; die SQLite-Doku erwähnt
    Cloud-Sync-Dienste nicht.
  - Unter Windows kann „Dokumente“ von OneDrive umgeleitet sein (Erfahrungswissen, nicht geprüft).
- **Zwei Rechner, eine Bibliothek:** Sperrdatei neben der Datenbank mit Rechnername und Zeit.
  Ist sie von einem anderen Rechner gesetzt, warnen statt weiterschreiben. Die Einzelinstanz
  (6.8) schützt nur auf demselben Rechner. Sync zwischen Geräten bleibt Nicht-Ziel (1).

#### Backups (umgesetzt 13.12.2026, F21)

**Stand der Umsetzung** (`crates/context-core/src/backup.rs`, `src-tauri/src/backups.rs`):
`VACUUM INTO` statt Backup-API zum Sichern (eine Datei, keine WAL-Reste), Prüfung mit
`integrity_check` und „ist eine context-Datenbank“; fehlerhafte Kopien werden gelöscht und
gemeldet. Dateiname `context-JJJJ-MM-TT_hhmmssZ-<anlass>.db` (UTC). Beim Start: vor einer
Migration sichern (scheitert das, wird nicht migriert und die App meldet es und beendet sich),
danach täglich, wenn das letzte älter als 24 h ist; solange die App läuft, wird stündlich
nachgesehen. Wiederherstellen über die Backup-API in die laufende Verbindung, vorher Sicherung
„vor Wiederherstellung“, danach Migrationen und Neuberechnung der abgeleiteten Daten; die
Oberfläche lädt neu. Bedienung in einer eigenen Ansicht „Backups“ („…“-Menü, Befehlspalette). Ein Backup aus einer neueren Version wird abgelehnt. Sicherungen vor
Migration/Wiederherstellung und von Hand bleiben zusätzlich 30 Tage. Ziel wählbar über den
Ordnerdialog (Einstellung `backupDir`, nur vom Backend schreibbar). Offen: beim endgültigen
Löschen das Bereinigen älterer Backups anbieten (bisher nur ein Hinweis in den Einstellungen).


- **Verfahren:** SQLite-Online-Backup-API (rusqlite-Feature `backup`) oder `VACUUM INTO`. Beide
  liefern laut SQLite einen konsistenten Schnappschuss einer laufenden Datenbank (backup.html,
  lang_vacuum.html, howtocorrupt.html 1.2). Kein einfaches Kopieren der Datei: Ein Kopieren
  mitten in einer Transaktion kann eine kaputte Kopie ergeben (howtocorrupt.html 1.2).
- **Wann:** beim Start, wenn das letzte Backup älter als 24 h ist, und **immer vor einer
  Schema-Migration** und vor einem Umzug.
- **Aufbewahrung:** 7 tägliche, 4 wöchentliche, 12 monatliche Stände (Vorschlag).
- **Prüfung:** `PRAGMA integrity_check` auf jedem Backup; ein Fehler wird in der App angezeigt.
- **Ziel:** Standard `<Bibliothek>/backups/`, frei wählbar mit Hinweis, dass ein Backup auf
  derselben Platte nicht gegen Plattenausfall schützt. Anders als die Datenbank selbst darf ein
  Backup in einem Sync-Ordner liegen (fertige, geschlossene Datei).
- **Anhänge:** Da sie unveränderlich sind, werden sie nur ergänzt, nie neu kopiert. Ein Backup
  der Datenbank ohne ihre Anhänge ist unvollständig.
- **Wiederherstellen in der App:** Liste der Backups, „Diesen Stand wiederherstellen“; der
  aktuelle Stand wird vorher selbst gesichert. Ein automatischer Test spielt ein Backup zurück.
- **Löschen und Datenschutz:** Backups enthalten endgültig gelöschte Dokumente und Personen
  (Daten Dritter). Beim endgültigen Löschen darauf hinweisen und anbieten, ältere Backups zu
  bereinigen; die Aufbewahrung ist damit zugleich die Frist, nach der Gelöschtes wirklich weg ist.
- **Verschlüsselung:** vorerst nicht für die Datenbank (SQLCipher). Bei eingeschalteter
  Festplattenverschlüsselung bringt das wenig, und ein verlorener Schlüssel heißt alle Daten
  verloren. Später optional für Backups in fremden Ordnern (Cloud).

#### Anhänge (umgesetzt 13.12.2026, F23)

**Stand der Umsetzung** (`crates/context-core/src/attachments.rs`, `src-tauri/src/attachments.rs`,
`src/editor/attachments.tsx`, `src/lib/attachments.ts`):
- Ablage wie unten geplant: `<app-daten>/attachments/<ab>/<sha256>.<endung>`, Tabelle
  `attachments` (Migration 0006). Endung aus dem ersten Dateinamen (für „Öffnen mit …“).
- **Annehmen:** Das Frontend schickt den Inhalt als Rohdaten (`invoke` mit `Uint8Array`), Name und
  Typ als Kopfzeilen. Es gibt keinen Befehl, der einen Pfad annimmt. Größte Datei 512 MB (geht als
  Ganzes durch den Speicher).
- **Reinziehen:** `dragDropEnabled: false` im Fenster, damit HTML5-Drop im Webview ankommt. Im
  Text erledigt das BlockNote (`uploadFile`), neben dem Text die Dokumentansicht (ans Ende),
  außerhalb einer Notiz die App (neue Notiz). Einfügen aus der Zwischenablage geht im Editor auch.
- **Blöcke:** BlockNotes `image`, `video`, `audio`; eigene `pdf` (eingebettete Ansicht des Systems),
  `textFile` (erste 20 KB/200 Zeilen) und `file` (Karte, ersetzt BlockNotes). Welcher Block, entscheidet
  `fileBlockAccept` (der letzte passende gewinnt) bzw. `fileKind` für neue Notizen.
- **Anzeige:** Protokoll `context-file://localhost/<sha256>` (Windows: `http://context-file.localhost/…`),
  eigener Thread, `Range` für Audio/Video (offene Bereiche in 8-MB-Stücken), HTML nur als Text,
  Antwort mit eigener CSP (`sandbox`). In der App-CSP für `img`, `media`, `frame`, `connect` freigegeben.
- **Öffnen im zugehörigen Programm:** Kopie im Temp-Ordner (`context-dateien/`), dann
  `tauri-plugin-opener`; die Ablage selbst bleibt unverändert.
- **Suche:** Dateiname und Bildunterschrift gehen in Suchindex und Textanfang.
- **Löschen:** Nach dem endgültigen Löschen von Dokumenten entfernt `gc_attachments` Dateien, auf die
  kein Block und keine Fassung mehr verweist (Suche nach `attachment:<hash>` in `blocks.props` und
  `block_versions.props`).
- **Backups:** Anhänge werden nach `<backups>/attachments/` gespiegelt (nur ergänzt). Beim
  Wiederherstellen werden fehlende Dateien von dort zurückgeholt. Die Spiegelung wird nie
  aufgeräumt: Endgültig Gelöschtes bleibt dort liegen (offen).
- **Ankerzeit** neuer Notizen aus Dateien: EXIF `DateTimeOriginal` (mit `OffsetTimeOriginal`, sonst
  Ortszeit), sonst `lastModified` der Datei; das früheste. EXIF liest `kamadak-exif` (JPEG, HEIF/HEIC,
  PNG, WebP, TIFF).
- **Noch offen:** Export der Dateien (Markdown verweist auf `attachment:<hash>`), Vorschaubilder,
  PDF-Volltext, MCP (sieht nur den Dateinamen im Text).

#### Anhänge – Entwurf (Bilder, PDFs)

- **Ablage:** als Dateien unter `attachments/`, benannt nach SHA-256 des Inhalts, nicht als BLOB
  in SQLite. Tabelle `attachments` (Hash, ursprünglicher Name, MIME-Typ, Größe, Importzeit);
  Blöcke speichern nur den Hash.
- **Warum Dateien:**
  - Unveränderliche, inhaltsadressierte Dateien passen zur Block-Historie: Alte Fassungen
    verweisen dauerhaft auf den richtigen Inhalt, Doppeltes liegt nur einmal da.
  - Die Datenbank bleibt klein; Backups bleiben schnell (siehe oben).
  - Ab etwa 100 KB liest SQLite BLOBs aus eigenen Dateien schneller als aus der Datenbank
    (intern-v-extern-blob.html). Achtung: Messung von 2011 mit SQLite 3.7.8, nur Lesen; Fotos und
    PDFs liegen meist darüber.
  - Ohne die App lesbar; ein Ordner mit unveränderlichen Dateien verträgt Sync-Dienste.
- **Einbinden heißt kopieren,** nicht auf die Originaldatei verweisen (die verschoben werden kann).
- **Reihenfolge beim Speichern:** erst Datei schreiben, dann Datenbankeintrag. Verwaiste Dateien
  entfernt ein Aufräumlauf; ein fehlender Anhang wird als solcher angezeigt.
- **Löschen:** Eine Datei darf erst weg, wenn keine Fassung mehr auf sie verweist (auch nicht im
  Papierkorb). Auf SSDs ist physisches Entfernen nicht garantiert (wie bei `secure_delete`).
- **Anzeige:** eigenes Protokoll (z. B. `context-file://<hash>`), das Rust auflöst; das Frontend
  bekommt keinen freien Dateizugriff. Hash-Namen schließen Pfadangriffe über Dateinamen aus.
- **Später:** Vorschaubilder als Cache (nicht im Backup), PDF-Text für FTS5, Export nach
  `attachments/` mit relativen Links im Markdown, MCP zeigt zunächst nur Name und Typ.
- **Ungeprüft:** BlockNote bringt Bild-/Dateiblöcke mit Upload-Callback mit (Trainingswissen).
- **Entscheidungen zur Bedienung (13.12.2026):**
  - Dateien in die Timeline ziehen legt eine neue Notiz an; in eine Notiz ziehen fügt sie dort ein.
  - Ankerzeit der neuen Notiz: Datum der Datei – bei Fotos das Aufnahmedatum (EXIF), sonst das
    Änderungsdatum.
  - Mehrere Dateien auf einmal in die Timeline: eine Notiz mit allen, Ankerzeit das früheste Datum.
  - Direkt dargestellt: Bilder, PDF, Audio und Video, Text und Code (gekürzte Vorschau). Alles
    andere als Dateikarte (Name, Größe), Klick öffnet die Datei im zugehörigen Programm.

### 6.12 Umbenennung in „Weile“ (13.12.2026, F12)

- Produktname und Kennung: `Weile`, `io.github.pwoehrl.weile` (vorher `context`,
  `io.github.pwoehrl.context`). Grund: Weitergabe ist geplant, „context“ ist generisch und
  kollidiert unter Linux mit ConTeXt. Weitergabe international → englische Oberfläche (F24).
- Die Kennung bestimmt die Ordner der App. **Übernahme beim ersten Start**
  (`library::adopt_previous_app`): Hat Weile noch keine `location.json` und im eigenen
  Standardordner keine Bibliothek, wird die Bibliothek der früheren App übernommen – ihr
  gewählter Ort, sonst ihr Standardordner. Es wird nichts kopiert; Weiles `location.json` zeigt
  auf die vorhandenen Daten. Verschieben in Weiles eigenen Ordner geht danach über „Speicherort“.
- **Unverändert** (Datenverträglichkeit): `context.db`, `context.lock`, Präfix der Backup-Dateien
  `context-…`, Protokoll `context-file://`, die Rust-Crates `context-core`/`context-mcp`/`context-app`.
- **Programmdatei** heißt seit dem 13.12.2026 `weile` (`[[bin]]` in `src-tauri/Cargo.toml`,
  `mainBinaryName` in `tauri.conf.json`), vorher `context-app`. Unter Linux ist das der Absender
  der Benachrichtigungen und der Befehl im `.deb` (`/usr/bin/weile`). Autostart-Einträge zeigen
  nach einem Start wieder auf die aktuelle Programmdatei (siehe OFFENE_PUNKTE.md 4c).
- **Neu benannt:** Fenster, Tray, Dialoge, Meldungen, Exportordner (`weile-export-…`),
  vCard-Datei (`weile-personen-…`), MCP-Servername (`weile`; ein schon eingetragener Agent mit
  dem Namen `context` funktioniert weiter, der Name ist nur ein lokaler Alias).
- Folgen auf dem Rechner: Benachrichtigungen müssen für „Weile“ neu erlaubt werden (an die Kennung
  gebunden); ein Autostart-Eintrag der früheren App bleibt liegen.
- **Logo** (F12): Punkt auf einer Zeitlinie mit zwei Ringen („zeitlich nah“), weiß auf der
  Akzentfarbe, der Punkt warm gelb („der Moment“). Quelle `src-tauri/icons/source.svg`, alle
  Größen per `npx tauri icon src-tauri/icons/source.svg -o src-tauri/icons` (ohne android/ios).
- **Menüleiste macOS** (F10): einfarbiges Template-Symbol `src-tauri/icons/tray-template.svg`,
  gerendert als 44×44-PNG `tray-template.png` (Linie, ein Ring, Punkt); macOS färbt es hell/dunkel.
  Windows und Linux zeigen im Tray das farbige App-Symbol.

### 6.13 Automatische Updates (13.12.2026, F25)

- **Plugin:** `tauri-plugin-updater` 2.14, nur in Rust benutzt (`src-tauri/src/updates.rs`); das
  Frontend ruft eigene Commands (`update_status`, `set_update_check`, `check_for_update`,
  `install_update`), die JS-Berechtigung `updater:default` ist deshalb nicht freigegeben.
- **Verteilung:** Das Code-Repo ist privat. Ein Token in der App, um private Releases zu laden,
  wäre für jeden mit der App auslesbar. Deshalb liegen Installer und `latest.json` im
  **öffentlichen Repo `pwoehrl/weile-releases`**; die Adresse steht in `tauri.conf.json`
  (`plugins.updater.endpoints`).
- **Signatur:** Das Plugin installiert nur Pakete mit gültiger Signatur zum öffentlichen Schlüssel
  (laut Tauri-Doku nicht abschaltbar). Der Schlüssel ist unabhängig von Apple-/Windows-Code-Signing.
  `pubkey` ist in `tauri.conf.json` **leer** und wird nur im Release-Workflow eingesetzt
  (`--config release.conf.json`, zusammen mit der Version aus dem Tag und
  `createUpdaterArtifacts`). Folge: CI-Artefakte und Entwicklungsversion suchen nicht nach
  Updates und brauchen keinen Schlüssel.
- **Ablauf in der App:** erste Suche 60 s nach dem Start, dann alle 6 h (abschaltbar, Einstellung
  `updates` in der Datenbank). Ein Fund wird gemeldet (einmal pro Version und Sitzung), nie still
  installiert: Weile läuft oft tagelang im Hintergrund, ein Neustart mitten in der Arbeit wäre
  störend. „Installieren und neu starten“ speichert zuerst (`flushAll`), dann laden, Signatur
  prüfen, installieren, `app.restart()`. Unter Windows beendet der Installer die App selbst
  (`installMode: passive`).
- **Paketarten:** Das Plugin wählt nach der Art der laufenden Installation
  (`{os}-{arch}-{installer}`, sonst `{os}-{arch}`): AppImage ersetzt sich selbst, `.deb` per
  `pkexec dpkg -i`, macOS ersetzt das `.app`, Windows startet NSIS oder MSI. Laut Quellcode des
  Plugins (2.14.1); die Updater-Seite der Tauri-Doku nennt für Linux nur das AppImage.
- **Release-Workflow** (`.github/workflows/release.yml`): Entwurf anlegen → drei Builds laden in den
  Entwurf → `scripts/updater-manifest.mjs` baut `latest.json` aus den `.sig`-Dateien → hochladen
  und veröffentlichen. Erst die Veröffentlichung macht `releases/latest/download/latest.json`
  sichtbar; so sieht keine App ein halbes Release. `tauri-action` wird nicht benutzt: Es schreibt
  `latest.json` aus jedem Matrix-Job per Lesen-Ändern-Schreiben ohne Sperre (laut Quellcode,
  `upload-version-json.ts`), parallele Jobs können sich Einträge überschreiben.

## 7. Projektstruktur & Werkzeuge

```
context/
├─ crates/context-core/       Rust-Kern ohne Tauri: Migrationen, Store (Diff, Historie, Kontext,
│                             Links/Tags, Suche, Papierkorb), vollständig mit cargo test geprüft
├─ crates/context-mcp/        MCP-Server für KI-Agenten (Werkzeuge, Markdown, HTTP + Token)
├─ src-tauri/                 Tauri-Hülle: dünne Commands → context-core, App-Datenverzeichnis
├─ src/                       React-App
│  ├─ api/                    ContextApi (Tauri) + In-Memory-Variante für Browser und Tests
│  ├─ editor/                 EditorAdapter: BlockNote-Schema (docLink, tag), Speichern
│  ├─ views/ components/ lib/
├─ docs/                      ARCHITECTURE.md, UI.md, spikes/
└─ spikes/                    Wegwerf-Experimente
```

Abweichung vom ersten Entwurf: Der Kern ist ein **eigenes Crate ohne Tauri-Abhängigkeit**. So
lassen sich Logik und Tests ohne WebView-Bibliotheken bauen, und die Tauri-Schicht bleibt dünn.

- **SQLite-Zugriff:** Vorschlag `rusqlite` (Feature `bundled` → eigene SQLite-Version mit FTS5,
  unabhängig vom System) + `rusqlite_migration`. Synchron hinter einem `Mutex<Connection>`; für eine
  Einzelnutzer-App reicht das. Alternative `sqlx` (async, Compile-Time-Checks) bringt hier wenig und
  verkompliziert den Build. **Nicht** `tauri-plugin-sql`, weil dort das Frontend SQL ausführt – das
  widerspricht dem Grundsatz „Logik in Rust“.
- `PRAGMA journal_mode = WAL`, `foreign_keys = ON`, `secure_delete = ON`.
- Typen zwischen Rust und TS: Vorschlag `specta`/`tauri-specta`, um TS-Typen aus Rust zu generieren
  (verhindert Drift). Alternativ von Hand gepflegt.
- **Tests:** Rust-Unit-Tests gegen In-Memory-SQLite für Diff, Coalescing, Rekonstruktion und
  Kontext-Abfragen (Kernlogik → hohe Abdeckung). Frontend: Vitest + Testing Library.
  Wichtigster Test: **Round-Trip** „Folge von Speicherständen → Rekonstruktion zu jedem Zeitpunkt
  liefert exakt den damaligen Stand“.
- **Zielplattformen: macOS, Windows, Linux.** CI (GitHub Actions) mit `cargo test`, `cargo clippy`,
  `npm test` auf allen drei; Builds per Matrix mit je einem nativen Runner (Tauri baut nicht
  plattformübergreifend). Artefakte: `.dmg` (macOS, Universal), `.msi`/NSIS (Windows),
  `.AppImage`/`.deb` (Linux).
- **Signierung:** Für den Eigengebrauch zunächst unsigniert (Gatekeeper/SmartScreen-Warnung muss
  einmal bestätigt werden). Für Weitergabe später: Apple Developer ID + Notarisierung, Windows
  Code-Signing-Zertifikat. Kosten/Verfahren vor Umsetzung prüfen (Stand hier: Trainingswissen).
  *Umsetzung (Phase 4):* Unter macOS **ad-hoc signiert** (`bundle.macOS.signingIdentity = "-"`).
  Laut Tauri-Doku ist das auf Apple Silicon nötig, weil dort jede App aus dem Internet signiert
  sein muss. Es erspart aber nicht die Freigabe unter „Datenschutz & Sicherheit“
  (<https://v2.tauri.app/distribute/sign/macos/>, Stand 17.05.2026). macOS-Runner ist `macos-26`:
  `macos-14` lehnte GitHub ab („configuration … is not supported“), und die Runner-Liste
  (<https://github.com/actions/runner-images>, Dezember 2026) führt nur noch 15 und 26.
- **Pfade:** SQLite-Datei im plattformüblichen App-Datenverzeichnis (Tauri `app_data_dir`).
  Geplant: frei wählbarer Bibliotheksordner (6.11).

## 8. Risiken

1. **BlockNote ist vor 1.0 und bricht APIs regelmäßig** (laut Changelog Breaking Changes in 0.56.0
   und 0.57.0, z. B. ESM-only ab 0.57.0).
   *Gegenmaßnahme:* exakte Version pinnen (kein `^`), Updates bewusst und mit Tests; BlockNote nur
   hinter einem `EditorAdapter` im Frontend. Das Backend kennt nur das Blockformat
   `{id, type, props, content, children}`.
2. **Lizenz:** Kern MPL-2.0 (kommerziell/closed-source nutzbar, Änderungen *an BlockNote-Dateien*
   bleiben MPL). Die `@blocknote/xl-*`-Pakete (u. a. PDF/DOCX/ODT-Export) sind GPL-3.0 oder
   kostenpflichtig → **nicht verwenden**, Export selbst bauen. Quelle für die Aufteilung ist nur das
   README; die LICENSE-Dateien sind noch zu prüfen.
3. **Block-IDs bei Teilen/Zusammenführen/Einfügen:** Die Doku sagt „a block will keep the same ID from
   when it's created until it's removed“, aber nicht, *welcher* Block beim Teilen (Enter mitten im
   Text) bzw. Zusammenführen (Backspace am Anfang) die alte ID behält. → **Prototyp-Test als erster
   Schritt von Phase 1.** Schlimmstenfalls wirkt ein Split wie „update + create“ – die Historie
   bleibt korrekt, nur die Zuordnung „dieser Absatz stammt von jenem ab“ fehlt.
4. **Wachstum der Historie:** Unkritisch bei Snapshots kleiner Blöcke; große Blöcke (Tabellen,
   Code) könnten auffallen. Messen statt vorab optimieren.
5. **Keine Klartextdateien:** Inhalte sind nicht mit anderen Editoren/Git bearbeitbar. Export
   (Markdown verlustbehaftet, JSON verlustfrei) sollte früh kommen, damit keine Datenfalle entsteht.
6. **Ich kann die Desktop-App nicht selbst bedienen:** Entwicklung/Tests laufen in einem
   Linux-Container; das Frontend lässt sich im Browser prüfen, das native Fenster nicht.

## 9. Offene Fragen

Derzeit keine. (Geklärt: Titel → 6.1a, Kontextfenster → 6.4, Tags → 6.5a, Löschen → 6.5b,
Export → 6.7, Plattformen → 7.)

## 10. Vorgeschlagene Phasen

1. **Grundgerüst:**
   0. *Spike:* BlockNote-ID-Verhalten bei Teilen, Zusammenführen, Einfügen, Verschieben und
      Undo/Redo automatisiert prüfen (Playwright im Browser) und dokumentieren.
   1. Tauri + React + BlockNote, Migrationen, Dokument anlegen/bearbeiten/speichern, Ankerzeit,
      einfache Timeline. Block-Diff + Historie im Backend mit Tests.
2. **Kontext:** Seitenleiste (zeitlich nah, gleichzeitig bearbeitet), Historienansicht mit
   Zeitschieberegler.
3. **Verknüpfungen & Suche:** `docLink` + `tag` mit Vorschlagsmenüs, Backlinks, FTS5-Suche, Export.
4. **Feinschliff:** Tastenkürzel, Packaging/Signierung für macOS, Windows, Linux.

## 11. Editor-Entscheidung: BlockNote statt Blok

| | BlockNote | Blok |
|---|---|---|
| Basis | ProseMirror + Tiptap | Fork von Editor.js (seit 11/2025) |
| Verbreitung (06.12.2026) | ~10,4k Sterne, 800 Forks; Editor von Tolaria | ~60 Sterne, 1 Fork |
| Finanzierung | NLnet, EU „Open Internet Stack“, Feature-Sponsoren (XWiki, DINUM) | nicht gefunden |
| Version | 0.57.1 (vor 1.0) | 3.0.0 |
| Lizenz | MPL-2.0 (Kern), `xl-*` GPL-3.0/kommerziell | Apache-2.0 |
| Stabile Block-IDs | dokumentiert | nicht dokumentiert gefunden |
| Änderungen pro Block | `getChanges()` mit Block, Vorstand, Quelle | `onChange`; Block-ID im Event nicht verifiziert |
| Erwähnungen / eigene Inline-Elemente | offizielles Beispiel + Vorschlagsmenü | kein Mention-Tool; Inline-API nicht verifiziert |

Ausschlaggebend: Verbreitung/Finanzierung (Bus-Faktor), dokumentierte ID-Stabilität und die fertige
Grundlage für `docLink`. Preis: Pre-1.0-Instabilität und größere Abhängigkeiten.

## Quellen

- Tolaria-Stack/Speicher: README und `docs/ARCHITECTURE.md` in
  <https://github.com/refactoringhq/tolaria> (gelesen am 06.12.2026).
- BlockNote: <https://github.com/TypeCellOS/BlockNote> (README, Releases) und
  <https://www.blocknotejs.org/docs/> (document-structure, supported-formats, manipulating-content,
  collaboration, reference/editor/events, extensions, Beispiel suggestion-menus-mentions), gelesen am
  06.12.2026. Fast alles stammt aus Projektquellen; unabhängiges Indiz für Praxistauglichkeit ist der
  Einsatz in Tolaria.
- Blok: <https://blokeditor.com/docs/> und <https://github.com/JackUait/blok>, gelesen am 06.12.2026.
- SQLite/FTS5, rusqlite, Tauri-Interna: aus Trainingswissen, nicht gesondert verifiziert.
- Speicherort, Backups, Anhänge (6.11): sqlite.org, gelesen am 10.12.2026 –
  <https://www.sqlite.org/wal.html>, <https://www.sqlite.org/howtocorrupt.html>,
  <https://www.sqlite.org/backup.html>, <https://www.sqlite.org/lang_vacuum.html>,
  <https://www.sqlite.org/intern-v-extern-blob.html>, <https://www.sqlite.org/useovernet.html>.
  Alles aus dem SQLite-Projekt selbst, also keine unabhängige Bestätigung. Zu Cloud-Sync-Diensten
  sagt keine der Seiten etwas; die Warnung dazu ist abgeleitet. Die Pfade von `app_data_dir` je
  Betriebssystem und der OneDrive-Hinweis: Trainingswissen, nicht geprüft.
- vCard (6.10): RFC 2426 (3.0), RFC 6350 (4.0) und die Apple-Erweiterungen aus Trainingswissen,
  nicht gegen die Texte geprüft. Nicht ausprobiert: Import der erzeugten Datei in Apple Kontakte,
  Google Kontakte oder Outlook.
- Hintergrundbetrieb (6.8): Tauri-Leitfaden <https://v2.tauri.app/learn/system-tray/>, docs.rs zu
  `tauri` 2.13.0 (`TrayIconBuilder`, `WindowEvent`, `CloseRequestApi`, `RunEvent`), Plugin-Doku
  <https://v2.tauri.app/plugin/single-instance/>, gelesen am 06.12.2026. `RunEvent::Reopen` fehlt in
  der Linux-Ansicht auf docs.rs und wurde im Quellcode von tauri 2.13.0 nachgesehen, ebenso das
  ⌘Q-Verhalten in tao 0.38.0 und das Panic in `libappindicator-sys` 0.10.0. GNOME zeigt ohne
  AppIndicator-Erweiterung keine Tray-Symbole: Red-Hat-Bug 1709401, GNOME-Issue
  gnome-shell#1014 (beide älter; aktueller Stand der Distributionen nicht geprüft).
- MCP (6.9): Spezifikation <https://modelcontextprotocol.io/specification/2025-11-25/basic/transports>
  (Streamable HTTP, Origin-Prüfung, Anmeldung), Quellcode und README von `rmcp` 3.12.1
  (`StreamableHttpServerConfig`: Host-Prüfung standardmäßig nur Loopback, Origin-Prüfung abschaltbar),
  gelesen am 09.12.2026. Beides stammt aus dem MCP-Projekt, ist also keine unabhängige Bestätigung.
  Befehl für Claude Code laut <https://code.claude.com/docs/en/mcp>; geprüft mit Claude Code
  2.1.340 (`claude mcp list` → verbunden, ein Agentenlauf mit `list_notes`/`context_around`).
  Heading-Ebenen 1–6 und Standard-Props im Quellcode von `@blocknote/core` 0.57 nachgesehen.
