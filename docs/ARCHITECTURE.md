# context – Architektur & Datenmodell (Entwurf v0.1)

> Status: **Entwurf zur Prüfung.** Noch kein Code. Alles hier ist verhandelbar; offene Punkte stehen
> am Ende unter [Offene Fragen](#9-offene-fragen) und [Risiken](#8-risiken).

## 1. Ziel

Eine lokale Desktop-App für Notizen/Dokumente, bei der der **Zeitpunkt** der primäre Bezugspunkt ist.

- Mit **einem Klick** ein neues Dokument anlegen (Ankerzeitpunkt = jetzt).
- Bearbeiten in einem **block-basierten Editor** ([Blok](https://blokeditor.com/)).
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
| Speicher       | **SQLite** (eine Datei im App-Datenverzeichnis), FTS5 für Volltextsuche        |
| Frontend       | **React + TypeScript + Vite**                                                  |
| Editor         | **Blok** (`@bloklabs/core`, `@bloklabs/react`, Apache-2.0)                     |
| Zeitmodell     | Ankerzeitpunkt pro Dokument (Default „jetzt“, editierbar) **+** Block-Historie  |
| Hauptansicht   | Timeline + zeitliche Kontext-Seitenleiste; Links/Backlinks ergänzend           |

Referenz für den Stack ist [Tolaria](https://github.com/refactoringhq/tolaria) (Tauri v2, React,
TypeScript). **Bewusste Abweichungen** von Tolaria:

- Tolaria speichert Markdown-Dateien (Dateisystem = Quelle der Wahrheit) mit einem JSON-Cache.
  Wir speichern in **SQLite**, weil zeitliche Abfragen und Block-Historie der Kern sind und Blok
  ohnehin JSON produziert (verlustfreie Ablage ohne Markdown-Konvertierung).
- Tolaria nutzt BlockNote, wir Blok.
- Tolaria ist AGPL-3.0 – **wir übernehmen keinen Code**, nur Ideen zum Stack.

## 3. Systemübersicht

```
┌──────────────────────────── Tauri-Fenster (WebView) ────────────────────────────┐
│ React-App                                                                       │
│  ├─ TimelineView        (Startansicht, Dokumente nach Ankerzeit)                │
│  ├─ DocumentView                                                                │
│  │   ├─ AnchorTimePicker                                                        │
│  │   ├─ EditorAdapter ── Blok (<BlokEditor data onSave>)                        │
│  │   └─ ContextSidebar  (zeitlich nah · gleichzeitig bearbeitet · Backlinks)    │
│  ├─ HistoryView         (Dokument zum Zeitpunkt X, Zeitschieberegler)           │
│  └─ api/  typisierte Wrapper um Tauri invoke()                                  │
└───────────────────────────────┬─────────────────────────────────────────────────┘
                                │ invoke (JSON, serde)
┌───────────────────────────────▼─────────────────────────────────────────────────┐
│ Rust (src-tauri)                                                                │
│  commands/   dünne Tauri-Commands, nur Validierung + Delegation                 │
│  service/    documents, save (Diff), history (Rekonstruktion), context, links   │
│  model/      Document, Block, OutputData (serde-Typen für Bloks JSON)           │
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

IDs sind **UUIDv7** als `TEXT` (zeitlich sortierbar, global eindeutig). Block-IDs kommen von Blok
und sind nur innerhalb eines Dokuments garantiert eindeutig → Blöcke werden über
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
  block_id    TEXT NOT NULL,              -- ID aus Blok
  type        TEXT NOT NULL,              -- 'paragraph', 'header', 'list', ...
  data        TEXT NOT NULL,              -- JSON (Blok block.data)
  tunes       TEXT,                       -- JSON (Blok block.tunes)
  updated_at  INTEGER NOT NULL,
  PRIMARY KEY (document_id, block_id)
);

-- Struktur (Reihenfolge + Verschachtelung) eines Dokuments als ein JSON-Objekt:
-- [{ "id": "...", "parent": null | "...", "indent": n }, ...] in Dokument-Reihenfolge.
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
  data        TEXT,
  tunes       TEXT,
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

-- Abgeleitete Daten (bei jedem Speichern aus `blocks` neu berechnet) -------------

CREATE TABLE links (
  source_document_id TEXT NOT NULL,
  source_block_id    TEXT NOT NULL,
  target_document_id TEXT NOT NULL,
  PRIMARY KEY (source_document_id, source_block_id, target_document_id)
);
CREATE INDEX idx_links_target ON links(target_document_id);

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

### 6.2 Speichern & Block-Diff

1. Blok ruft `onSave(outputData)` gebündelt/entprellt auf (laut Blok-Doku auf der fallenden Flanke
   eines Batch-Fensters). Frontend schickt `save_document(document_id, outputData)`.
2. Rust parst `OutputData`, und in **einer Transaktion**:
   - Für jeden Block: Vergleich mit `blocks` (über `type`/`data`/`tunes`, JSON kanonisch serialisiert).
     - neu → `create`, geändert → `update`, fehlt → `delete`.
   - Struktur (IDs + `parent` + `indent` in Reihenfolge) mit `document_structure` vergleichen.
   - `blocks`, `document_structure`, `links`, `blocks_fts` aktualisieren.
3. **Coalescing:** Ist die letzte Version desselben Blocks ein `update`/`create` mit
   `now - last_edit < 30 s`, wird **diese Zeile überschrieben** (`data`, `last_edit`), statt eine
   neue anzulegen. `valid_from` bleibt der Beginn der Bearbeitungsphase. Gleiches für die Struktur.
   Das Fenster (30 s) ist eine Einstellung.

### 6.3 Stand zum Zeitpunkt T rekonstruieren

1. Struktur: letzte `structure_versions`-Zeile mit `valid_from <= T`.
2. Für jede Block-ID darin: letzte `block_versions`-Zeile mit `valid_from <= T` und `op != 'delete'`.
3. Daraus `OutputData` zusammensetzen → Blok im **Read-only-Modus** anzeigen.

Bekannte Unschärfe: Durch Coalescing sind Zwischenstände innerhalb eines 30-s-Fensters nicht
abrufbar. Das ist gewollt.

### 6.4 Zeitlicher Kontext (Seitenleiste)

Drei Abschnitte, alle aus Indizes beantwortbar:

1. **Zeitlich nah:** Dokumente mit `anchor_at` im Fenster ±N (Default: gleicher Tag, sortiert nach
   `|anchor_at − mein anchor_at|`).
2. **Gleichzeitig bearbeitet:** Dokumente, die `block_versions` mit `valid_from` innerhalb der
   Bearbeitungszeiträume des aktuellen Dokuments haben („woran habe ich parallel gearbeitet?“).
   Dieser Kontext fällt aus der Block-Historie quasi gratis ab.
3. **Backlinks:** `links WHERE target_document_id = ?`.

### 6.5 Links zwischen Dokumenten

- Blok hat ein eingebautes **Link-Inline-Tool** (gespeichert als `link`-Mark mit `href`). Interne
  Links bekommen ein eigenes Schema: `context://doc/<uuid>`. Klicks darauf fängt das Frontend ab und
  navigiert intern.
- Blok listet zusätzlich ein Block-Tool **„Page link“** („a link to an existing page in your app“);
  ob es für uns passt, ist noch **nicht geprüft**.
- Beim Speichern extrahiert Rust alle `context://doc/…`-Ziele aus den Blöcken → Tabelle `links`.
- Komfort (später): Autovervollständigung beim Tippen (`[[` oder `@`) als eigenes Inline-Tool.
  Die API dafür ist in Bloks Doku vorhanden, aber von mir **noch nicht geprüft**.

### 6.6 Suche

FTS5 über den Klartext der Blöcke (aus Bloks Text-Segmenten extrahiert). Ergebnisse werden
standardmäßig **nach Ankerzeit** gruppiert/sortiert, nicht nur nach Relevanz.

## 7. Projektstruktur & Werkzeuge

```
context/
├─ src-tauri/                 Rust-Crate (Tauri v2)
│  ├─ src/{main.rs, lib.rs}
│  ├─ src/commands/  src/service/  src/model/  src/db/
│  ├─ migrations/             SQL-Migrationen (nummeriert)
│  └─ tauri.conf.json
├─ src/                       React-App
│  ├─ api/  components/  views/  editor/  (EditorAdapter + Blok-Konfiguration)
├─ docs/ARCHITECTURE.md
└─ package.json, vite.config.ts
```

- **SQLite-Zugriff:** Vorschlag `rusqlite` (Feature `bundled` → eigene SQLite-Version mit FTS5,
  unabhängig vom System) + `rusqlite_migration`. Synchron hinter einem `Mutex<Connection>`; für eine
  Einzelnutzer-App reicht das. Alternative `sqlx` (async, Compile-Time-Checks) bringt hier wenig und
  verkompliziert den Build. **Nicht** `tauri-plugin-sql`, weil dort das Frontend SQL ausführt – das
  widerspricht dem Grundsatz „Logik in Rust“.
- `PRAGMA journal_mode = WAL`, `foreign_keys = ON`.
- Typen zwischen Rust und TS: Vorschlag `specta`/`tauri-specta`, um TS-Typen aus Rust zu generieren
  (verhindert Drift). Alternativ von Hand gepflegt.
- **Tests:** Rust-Unit-Tests gegen In-Memory-SQLite für Diff, Coalescing, Rekonstruktion und
  Kontext-Abfragen (Kernlogik → hohe Abdeckung). Frontend: Vitest + Testing Library.
  Wichtigster Test: **Round-Trip** „Folge von Speicherständen → Rekonstruktion zu jedem Zeitpunkt
  liefert exakt den damaligen Stand“.
- CI: GitHub Actions mit `cargo test`, `cargo clippy`, `npm test`, Build für Linux (macOS/Windows
  später).

## 8. Risiken

1. **Blok ist sehr jung.** Laut README Fork von Editor.js seit November 2025; GitHub zeigt (Stand
   06.12.2026) ~60 Sterne, 1 Fork. Die Doku ist umfangreich und aktuell gepflegt, aber das
   **Bus-Faktor-Risiko ist hoch**.
   *Gegenmaßnahme:* Blok nur hinter einem `EditorAdapter` im Frontend verwenden; das Backend kennt
   nur das generische Blockformat `{id, type, data, tunes, parent}`. Fallback wäre BlockNote
   (Tolarias Editor) oder Editor.js – ein Wechsel würde dann „nur“ eine Datenmigration der
   `data`-Felder erfordern.
2. **Block-IDs:** Die Historie setzt stabile Block-IDs voraus. Unklar ist, ob Blok IDs beim
   Kopieren/Einfügen, Zusammenführen oder Aufteilen von Blöcken neu vergibt. Muss mit einem
   Prototyp geprüft werden – sonst wirkt ein Split wie „delete + create“ (Historie bricht ab, aber
   nichts geht verloren).
3. **Wachstum der Historie:** Unkritisch bei Snapshots kleiner Blöcke; große Blöcke (Tabellen,
   Code) könnten auffallen. Messen statt vorab optimieren.
4. **Keine Klartextdateien:** Inhalte sind nicht mit anderen Editoren/Git bearbeitbar. Export
   (Markdown/JSON) sollte früh kommen, damit keine Datenfalle entsteht.
5. **Ich kann die Desktop-App nicht selbst bedienen:** Entwicklung/Tests laufen in einem
   Linux-Container; das Frontend lässt sich im Browser prüfen, das native Fenster nicht.

## 9. Offene Fragen

1. Kontextfenster der Seitenleiste: gleicher Tag, ±X Stunden, oder einstellbar?
2. Soll es neben Links auch **Tags** geben?
3. Titel: eigenes Feld oder erste Überschrift des Dokuments? (Blok kennt `title` in `OutputData`.)
4. Löschen: nur Soft Delete (Papierkorb) oder auch endgültiges Löschen inkl. Historie?
5. Export-Format(e) für v1.
6. Zielplattformen für Builds (macOS, Windows, Linux)?

## 10. Vorgeschlagene Phasen

1. **Grundgerüst:** Tauri + React + Blok, Migrationen, Dokument anlegen/bearbeiten/speichern,
   Ankerzeit, einfache Timeline. Block-Diff + Historie im Backend mit Tests.
2. **Kontext:** Seitenleiste (zeitlich nah, gleichzeitig bearbeitet), Historienansicht mit
   Zeitschieberegler.
3. **Verknüpfungen & Suche:** interne Links, Backlinks, FTS5-Suche, Export.
4. **Feinschliff:** Autovervollständigung für Links, Tastenkürzel, Packaging/Signierung.

## Quellen

- Tolaria-Stack/Speicher: README und `docs/ARCHITECTURE.md` in
  <https://github.com/refactoringhq/tolaria> (gelesen am 06.12.2026).
- Blok: <https://blokeditor.com/docs/> (Seiten output-data, block-data, link, events-api, config,
  blok-editor) und <https://github.com/JackUait/blok> (README, package.json), gelesen am 06.12.2026.
- SQLite/FTS5, rusqlite, Tauri-Interna: aus Trainingswissen, nicht gesondert verifiziert.
