# Sync Etappe 4: offene Notizen schützen, Konflikte und Löschfragen – Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Eine offene Notiz überschreibt nie mehr, was vom anderen Gerät kam, und alles, was auf zwei Geräten
verschieden geändert oder gelöscht wurde, lässt sich in Weile ansehen und entscheiden.

**Architecture:** Der Editor schickt beim Speichern mit, von welchem Stand jeder bearbeitete Block ausging.
Kennt er eine inzwischen eingespielte Fassung nicht, schreibt der Kern seine Eingabe als **nebenläufige**
Version. Zusammenführen, Konflikt und Konvergenz erledigt damit der Code aus Etappe 2; der Editor
übernimmt das Ergebnis blockweise. Darauf setzen die Dialoge für Konflikte und Löschfragen auf.

**Tech Stack:** Rust (`weile-core`, `src-tauri`), Tauri 2, React/TypeScript, BlockNote, vitest, Playwright.
Keine neuen Abhängigkeiten.

**Spec:** `docs/superpowers/specs/2026-12-21-sync-design.md`, Abschnitte 4, 6, 10 und 12. Dazu
`docs/OPEN_ITEMS.md` 2k bis 2m.

## Vom Nutzer entschieden

- **V1 (21.12.):** Schutz offener Notizen in dieser Etappe; ohne ihn kein Sync in PROD.
- **V4 (22.12.):** Reparatur Stufe 3 („Stand von <Gerät> übernehmen“, Spec 12) **entfällt vorerst**. Meldung,
  Diagnose und neues Beitreten bleiben.
- Die Freigabe in PROD wartet auf den Test mit echten Geräten (Aufgabe 11).

## Abweichungen von der Spec (mit diesem Plan freigegeben)

1. **Weiterschreiben löst einen Konflikt nicht auf.** Seit Etappe 2 nennt jede neue Version alle Köpfe als
   Basis; der Konflikt verschwände nach dem nächsten Tastendruck, ohne dass jemand gewählt hat. Künftig
   nennt sie nur den Gewinner. Aufgelöst wird durch Wählen oder durch Löschen des Blocks.
2. **Der Editor wird nicht neu geladen,** sondern blockweise nachgeführt (6). So bleiben Cursor, Scrollstand
   und „Rückgängig“ für die eigenen Eingaben.
3. **Zwei Fenster mit derselben Notiz** auf einem Gerät folgen denselben Regeln. Heute gewinnt still das
   Fenster, das zuletzt speichert.
4. **Wahl je Stelle, nicht je Feld.** Bei drei gleichzeitigen Fassungen kann eine Wahl ein zweites strittiges Feld
   mit entscheiden (OPEN_ITEMS 2k). Es geht nichts verloren; bleibt offen.

## Global Constraints

- Texte der Oberfläche Deutsch und Englisch über `t()`/`tn()`, im Kern über `tr!`. Kommentare Deutsch.
- Eine Eingabe geht nie verloren (Anti-Ziel). Im Zweifel entsteht ein Konflikt, nie ein stilles Überschreiben.
- Jede Regel im Kern ist eine Funktion der Versionen, nicht der Ankunftsreihenfolge.
- Schreibende Befehle nehmen `WriteDb` (`every_command_is_guarded_or_reads`). Die Bibliothek nie gesperrt
  halten, während auf den Knoten gewartet wird.
- Kein neues Schema, keine Protokolländerung (Schema 18, Protokoll 1).
- Aufrufe ohne `base` verhalten sich wie bisher (Dialoge, Agenten, MCP, Import).
- Dialoge über der App gehören in `covered` (`src/App.tsx`).
- Vor jedem Commit: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`,
  `npm run typecheck` und die Tests der berührten Teile.

## Review Focus

Was der Nutzer am ehesten trifft und die Beispiele der Spec nicht nennen:

1. Beim Tippen in Block A ändert das andere Gerät **denselben** Block: Der Text hier bleibt stehen, der andere
   wird wählbar, auch wenn man sofort weitertippt (Aufgaben 1, 2, 4).
2. Nur ein Haken hier, Text dort, im selben Block: beides gilt, kein Konflikt, auch wenn das andere Gerät seine
   Version seither mehrfach fortgeschrieben hat (Aufgabe 2).
3. Eingaben, **während** das Speichern läuft und fremde Blöcke mitbringt, bleiben erhalten (Aufgabe 4).
4. Die Notiz wird drüben in den Papierkorb gelegt oder endgültig gelöscht, während hier Ungespeichertes
   steht (Aufgaben 2, 4).
5. Zwei offene Dialoge auf zwei Geräten zur selben Frage: Die zweite Antwort bekommt einen klaren Satz, keinen
   Rohfehler (Aufgaben 7, 8).

## Dateien

| Datei | Zweck |
|---|---|
| `crates/weile-core/src/sync/basis.rs` (neu) | Marken für „von hier ausgegangen“, Feldvergleich, Wahl der Basen |
| `crates/weile-core/src/sync/review.rs` (neu) | Konflikte und Löschfragen mit Titel, Gerät und Text zum Anzeigen |
| `crates/weile-core/tests/sync_open_editor.rs` (neu) | Tests zu Aufgaben 1 und 2 |
| `src/lib/liveMerge.ts` (neu) | Reine Funktion: gesendet, jetzt, zusammengeführt → Schritte für den Editor |
| `src/components/ConflictDialog.tsx`, `src/components/PurgeQuestions.tsx` (neu) | Wählen und Antworten |
| `src/editor/Editor.tsx`, `src/views/DocumentView.tsx`, `src/views/PersonView.tsx` | Schutz, Hinweise, Markierung |
| `src/views/SyncView.tsx`, `src/App.tsx` | Liste, Meldungen, Befehlspalette |
| `src-tauri/src/lib.rs`, `src-tauri/src/sync/{mod,manager,commands}.rs` | Befehle und Ereignisse |

---

### Task 1: Ein Konflikt überlebt weitere Bearbeitungen

**Files:** Modify `store.rs` (`write_block_version`, `write_document_version`), `people.rs` (`write_version`),
`sync/conflicts.rs`, alle in `crates/weile-core/src`. Test: `crates/weile-core/tests/sync_open_editor.rs`.

**Interfaces:**
- Produces: `pub(crate) enum Bases<'a> { Edit, Resolve, Seen(&'a [(String, i64)]) }`, letzter Parameter der drei
  Schreibfunktionen. `Edit`: Gibt es eine Konfliktzeile zum Objekt, ist nur ihr `winner_uid` (mit aktueller
  `rev`) Basis, sonst alle Köpfe. `Resolve`: alle Köpfe. `Seen`: genau diese (Aufgabe 2).
- Zusammengefasst werden darf bei `Edit` auch mit mehreren Köpfen, wenn der Gewinner vom eigenen Gerät und im
  Zeitfenster ist. Bei `Resolve` und `Seen` nie.
- Bleibt danach mehr als ein Kopf, wird das Objekt neu zusammengeführt (`materialize_*`), damit
  `sync_conflicts` den neuen Gewinner nennt. Löschen eines Blocks nutzt `Resolve`.

- [ ] **Step 1: Tests schreiben.** Zwei Stores mit Konflikt am Block `x` („Variante A“, „Variante B“), dann:

```rust
#[test] fn typing_on_keeps_the_conflict()       // a.save("Variante B!") → sync_conflicts().len() == 1, winner = neue Version,
                                                // other_uids unverändert; nach Austausch auf b dasselbe
#[test] fn ticking_a_block_in_conflict_keeps_it()
#[test] fn deleting_the_block_settles_it()      // sync_conflicts().is_empty() auf beiden
#[test] fn choosing_settles_it_after_more_typing() // resolve_conflict(other) → Text „Variante A“, leer auf beiden
#[test] fn title_conflict_survives_title_anchor_and_trash() // Titel, Zeitpunkt, Papierkorb: Zeile bleibt
#[test] fn person_field_conflict_survives_other_fields()
```

- [ ] **Step 2:** `cargo test -p weile-core --test sync_open_editor` → FAIL (Konfliktliste leer).
- [ ] **Step 3: `Bases` umsetzen** wie unter Interfaces; `resolve_conflict` übergibt `Resolve`.
- [ ] **Step 4:** Dieselben Tests und `cargo test -p weile-core --test sync_property --test sync_exchange` → PASS.
  Tests, die das Auflösen durch Bearbeiten festhielten, auf Abweichung 1 umstellen und im Bericht nennen.
- [ ] **Step 5: Commit** „Sync: Weiterschreiben löst einen Konflikt nicht mehr auf“.

### Task 2: Speichern mit Ausgangsstand

**Files:** Create `sync/basis.rs`; modify `model.rs`, `store.rs`, `people.rs`, alle in `crates/weile-core/src`. Test:
`sync_open_editor.rs`, `sync_property.rs`.

**Interfaces:**
- Consumes: `Bases::Seen` aus Task 1.
- Produces (serde camelCase, `ts`-Export):

```rust
/// Köpfe eines Objekts als undurchsichtige Marke für die Oberfläche (JSON wie `bases`).
pub type Heads = String;
pub struct DocumentHeads { pub meta: Heads, pub structure: Heads, pub blocks: BTreeMap<String, Heads> }
/// Ein seit dem Ausgangsstand bearbeiteter Block; `before: None` = hier neu angelegt.
pub struct EditedBlock { pub id: String, pub heads: Option<Heads>, pub before: Option<Block> }
pub struct SaveBase { pub meta: Heads, pub edited: Vec<EditedBlock>, pub removed: Vec<EditedBlock>,
                      /// `None`: Reihenfolge und Einrückung hier nicht geändert.
                      pub structure: Option<Heads> }
pub struct MergedDocument { pub blocks: Vec<Block>, pub heads: DocumentHeads }
// SaveResult zusätzlich: `saved: BTreeMap<String, Heads>` (eigene Fassung je geschriebenem Block),
// `saved_structure: Option<Heads>`, `merged: Option<MergedDocument>` (Stand weicht vom Gesendeten ab)

impl Store {
    pub fn document_heads(&self, id: &str) -> Result<DocumentHeads>;
    pub fn save_document_from(&mut self, id: &str, blocks: &[Block], base: &SaveBase, now: i64) -> Result<SaveResult>;
    pub fn set_title_from(&mut self, id: &str, title: &str, before: &str, heads: &str, now: i64) -> Result<DocumentMeta>;
    pub fn person_heads(&self, id: &str) -> Result<Heads>;
    pub fn update_person_from(&mut self, id: &str, data: &PersonData, before: &PersonData, heads: &str, now: i64) -> Result<Person>;
}
```

**Regeln je bearbeitetem Block** (Felder wie `block_fields`; Titel und Personenfelder genauso):
1. Köpfe gleich der Marke → speichern wie heute.
2. Sonst: geänderte Felder = `before` ≠ gesendet. Neue Fassung = **aktueller** Stand plus nur diese Felder. Das
   ist nötig, weil eine Gegenstelle ihre Version fortschreibt (`rev`): Sonst stellte ein Haken hier ihren
   älteren Text wieder her.
3. Ist eines dieser Felder auch im aktuellen Stand anders als `before` und anders als gesendet, ist es strittig →
   `Bases::Seen(Marke)`, danach zusammenführen. Sonst `Bases::Edit`.
4. Ein entfernter Block mit unbekannter Fassung → Löschung mit `Seen` (ergibt Konflikt „gelöscht“, Spec 4.2).
   Fehlt ein bearbeiteter Block im aktuellen Stand, gewinnt die Bearbeitung, ebenfalls mit `Seen`.
5. Blöcke, die nicht in `edited`/`removed` stehen, werden nie geschrieben und nie gelöscht.
6. Reihenfolge: nur bei `structure: Some`; kennt die Marke einen Kopf nicht, mit `Seen`, dann Drei-Wege wie 4.3.
7. Liegt das Dokument nach dem Einspielen im Papierkorb und `base` enthält Bearbeitungen: Es kommt zurück
   (Spec 4.5), statt „liegt im Papierkorb“ zu melden, aber nur, wenn `SaveBase::meta` die Papierkorb-Version
   nicht kannte. Endgültig gelöscht → Fehler „Nicht gefunden“ wie heute.

- [ ] **Step 1: Tests schreiben** (Stores `a`, `b`; `b` ist der offene Editor mit altem Stand):

```rust
#[test] fn foreign_block_is_not_deleted_by_an_old_editor()  // a fügt „y“ ein; b speichert nur x → y bleibt, merged = Some
#[test] fn other_blocks_take_the_foreign_text()             // a ändert y, b ändert x → beides, kein Konflikt
#[test] fn same_block_becomes_a_conflict()                  // Gewinner = b, other = a, Text hier = b
#[test] fn same_block_conflict_survives_two_more_saves()
#[test] fn tick_here_text_there_is_no_conflict()            // auch nachdem a dieselbe Version (rev) dreimal fortschrieb
#[test] fn same_change_on_both_sides_is_no_conflict()
#[test] fn block_removed_here_edited_there_is_a_deleted_conflict()
#[test] fn block_removed_there_edited_here_stays()
#[test] fn order_changed_on_both_sides_keeps_all_blocks()
#[test] fn trashed_there_edited_here_comes_back()
#[test] fn trashed_here_before_loading_is_still_refused()
#[test] fn purged_there_edited_here_reports_not_found()     // merged/Fehler, Text liegt beim Aufrufer (onLost)
#[test] fn title_and_person_follow_the_same_rules()
#[test] fn second_window_does_not_overwrite_the_first()     // ein Store, zwei Ausgangsstände
#[test] fn without_unknown_versions_nothing_changes()       // Versionen und Zusammenfassen wie save_document
```

- [ ] **Step 2:** Lauf → FAIL (Funktionen fehlen).
- [ ] **Step 3: Umsetzen.** `save_document` und `save_document_from` teilen sich das Schreiben eines Blocks.
- [ ] **Step 4: Eigenschaftstest erweitern:** `sync_property.rs` bekommt die Aktion „aus altem Stand speichern“
  (Ausgangsstand 1 bis 5 Schritte alt). Zusätzlich zur Konvergenz gilt: Jeder getippte Text steht im Stand, in
  einem Konflikt oder in der Historie einer Version.
- [ ] **Step 5:** `cargo test -p weile-core` → PASS. Messen: `save_document_from` bei 1.700 Blöcken ohne
  Unbekanntes höchstens 10 % langsamer als `save_document` (Zahl in den Bericht).
- [ ] **Step 6: Commit** „Sync: Speichern kennt den Stand, von dem der Editor ausging“.

### Task 3: Befehle und Schnittstelle

**Files:** `src-tauri/src/lib.rs`, `src/api/{types,tauri,memory}.ts`, `src/api/generated.ts`, `src/DocWindow.tsx`.
Tests: `src-tauri` (Befehlstests), `src/api/memory.test.ts`.

**Interfaces (Produces):**

```ts
getDocument(id): Promise<DocumentData>          // + heads: DocumentHeads
getPerson(id): Promise<Person & { heads: string }>
saveDocument(id, blocks, base?: SaveBase): Promise<SaveResult>
setTitle(id, title, base?: { before: string; heads: string }): Promise<DocumentMeta & { heads: string }>
updatePerson(id, data, base?: { before: PersonData; heads: string }): Promise<Person & { heads: string }>
```

- `memory.ts` bildet die Regeln 1 bis 5 aus Task 2 nach und bekommt `testing.foreignEdit(id, blocks, device?)`, das
  wie ein eingespieltes Paket wirkt und `documents-changed` auslöst.
- `open.merge_pending` bleibt und läuft vor `save_document_from`.

- [ ] **Step 1: Tests:** `save_with_base_returns_the_merged_document`, `save_without_base_is_unchanged`,
  `pending_task_edit_survives_a_save_with_base` (Rust); `foreign edit is kept when saving with a base` (vitest).
- [ ] **Step 2:** Lauf → FAIL. **Step 3:** umsetzen, `generated.ts` mit dem Bindings-Test erzeugen.
- [ ] **Step 4:** `cargo test -p weile-app`, `npx vitest run src/api` → PASS.
- [ ] **Step 5: Commit** „App: Speichern nimmt den Ausgangsstand entgegen“.

### Task 4: Offene Notiz

**Files:** Create `src/lib/liveMerge.ts` (+ `.test.ts`); modify `src/editor/Editor.tsx`, `src/views/DocumentView.tsx`.
Test: `src/editor/liveMerge.dom.test.tsx`, `src/views/foreign.test.tsx`, `e2e/sync.spec.ts`.

**Interfaces (Produces):**

```ts
export type Step =
  | { kind: 'update'; block: BlockJson } | { kind: 'remove'; id: string }
  | { kind: 'insert'; block: BlockJson; after: string | null; parent: string | null }
  | { kind: 'replaceAll'; blocks: BlockJson[] };   // nur, wenn sich hier seit `sent` nichts geändert hat
export function liveMerge(sent: BlockJson[], live: BlockJson[], merged: BlockJson[]): { steps: Step[]; kept: Set<string> };
```

`kept`: hier seit `sent` bearbeitete Blöcke; sie werden nicht angefasst.

**Verhalten:**
- Der Editor merkt sich je Block Ausgangsinhalt und Marke. Ausgangsinhalt ist, was **BlockNote** nach dem Laden
  liefert (`editor.document`), nicht das Geladene: BlockNote ergänzt Vorgaben, das wären sonst Bearbeitungen.
- Nach dem Speichern: übernommene Blöcke → Inhalt und Marke aus `merged`; Blöcke in `kept` → gesendeter Inhalt und
  Marke aus `saved`. Marke und Ausgangsinhalt sind ein Paar: Fehlt ein Block in `saved` (nichts zu schreiben), behält
  er beides, die alte Marke und den alten Ausgangsinhalt, und seine Änderung geht beim nächsten Speichern wieder mit.
- `documents-changed`: erst `flush`, dann, wenn nichts offen ist, `getDocument` und denselben Weg mit
  `sent` = Ausgangsinhalt.
- Schritte erst anwenden, wenn 1.000 ms nicht getippt wurde und keine IME-Eingabe läuft (`compositionstart/-end`).
  Ein neueres Ergebnis ersetzt das wartende.
- Angewendet in einer Transaktion ohne Rückgängig-Eintrag (`addToHistory: false`) und ohne `dirty` zu setzen.
- Scrollposition: Der oberste sichtbare Block bleibt an seiner Stelle.
- Titel: nicht in Bearbeitung → übernehmen. Sonst entscheidet `setTitle` mit `base`.
- Papierkorb drüben, hier nichts offen → schreibgeschützte Ansicht. Endgültig gelöscht → vorhandener Hinweis;
  Ungespeichertes geht über `onLost` an `keepLost`.
- Statt des bisherigen Hinweises samt „Neu laden“ erscheint 6 s lang „Auf „<Gerät>“ geändert“, nur wenn sich
  Sichtbares geändert hat. Das Gerät liefert Aufgabe 6; bis dahin „Auf einem anderen Gerät geändert“.
- Während die Historie offen ist, wird nur gemerkt; beim Zurückkehren wird geladen.

- [ ] **Step 1: Tests `liveMerge`:** fremder Block eingefügt (vorn, Mitte, eingerückt), geändert, entfernt; hier
  bearbeiteter Block bleibt; hier neuer Block bleibt an seiner Stelle; Reihenfolge drüben geändert; nichts
  geändert → keine Schritte.
- [ ] **Step 2: Tests im echten Editor (jsdom):**
  `foreign text appears while the cursor stays`, `typing during a running save is kept`,
  `undo does not remove foreign text`, `applies only after the pause`, `waits for the end of an IME composition`,
  `loading alone sends no edits`, `next save after a merge sends no foreign block as edited`.
- [ ] **Step 3: Tests der Ansicht:** Titel, Papierkorb, endgültig gelöscht mit Ungespeichertem, Historie offen, zwei
  Ansichten nebeneinander, Notizfenster.
- [ ] **Step 4:** Lauf → FAIL. **Step 5:** umsetzen. **Step 6:** `npx vitest run src/lib src/editor src/views` → PASS.
- [ ] **Step 7: Browser-Test** in `e2e/sync.spec.ts`: tippen, fremde Änderung an anderem Block, weitertippen; beides
  steht da, der Cursor bleibt. `npm run test:e2e -- sync` → PASS.
- [ ] **Step 8: Commit** „Offene Notiz übernimmt Änderungen vom anderen Gerät“.

### Task 5: Offene Person

**Files:** `src/views/PersonView.tsx`, `src/views/people.test.tsx`.

- Wie Task 4 je Feld: `updatePerson` mit `base`; nach `documents-changed` mit `""` neu lesen (Personen haben kein eigenes Ereignis); Felder ohne eigene Änderung
  übernehmen, das Feld mit dem Fokus erst nach 1.000 ms Pause.

- [ ] **Step 1: Tests:** `foreign company appears while the name is being typed`,
  `saving the name keeps the foreign phone number`, `purged person shows a notice and keeps the unsaved text`.
- [ ] **Step 2:** FAIL → **Step 3:** umsetzen → **Step 4:** PASS → **Step 5: Commit** „Offene Person übernimmt Änderungen“.

### Task 6: Konflikte und Fragen lesen, beantworten, melden

**Files:** Create `crates/weile-core/src/sync/review.rs`; modify `src-tauri/src/sync/{mod,manager,commands}.rs`,
`src/api/*`, `src/lib/sync.ts`. Tests: `crates/weile-core/tests/sync_open_editor.rs`, `src-tauri/src/sync/flow_tests.rs`.

**Interfaces (Produces):**

```rust
pub struct ConflictSide { pub uid: String, pub device: String, pub at: i64, pub current: bool,
    /// `None`: gelöscht (nur bei `kind == "deleted"`).
    pub block: Option<Block>, /// Titel bzw. Wert des Personenfelds.
    pub text: Option<String> }
pub struct ConflictView { pub conflict: SyncConflict, pub title: String, pub sides: Vec<ConflictSide> }
impl Store {
    pub fn conflict_views(&self, object_id: Option<&str>) -> Result<Vec<ConflictView>>;
    /// Gerät der neuesten Fassung des Objekts, wenn es nicht dieses ist (für „Auf <Gerät> geändert“).
    pub fn last_foreign_device(&self, object: &SyncObject) -> Result<Option<String>>;
}
```

```ts
syncConflicts(objectId?: string): Promise<ConflictView[]>
syncResolveConflict(conflict: SyncConflict, uid: string): Promise<void>
syncQuestions(): Promise<PurgeQuestionView[]>       // PurgeQuestion + Gerätenamen
syncAnswerQuestion(question: PurgeQuestion, keep: boolean): Promise<void>
onSyncNotice(h: (n: SyncNotice) => void)            // { kind: 'restoredFromTrash' | 'question', id, title, device }
onAttachmentArrived(h: (hash: string) => void)
```

- `device` ist eine Kennung; der Befehl setzt den Namen aus `sync_peers` ein, für das eigene Gerät `null`, für ein
  unbekanntes „einem anderen Gerät“.
- Nach Wahl und Antwort: `documents-changed` (Person: `""`) und `notify_changed`, damit beides sofort hinübergeht.
- Ist der Konflikt oder die Frage inzwischen erledigt, liefert der Befehl den Fehler `settled` („Schon auf einem anderen
  Gerät entschieden.“ / „Already decided on another device.“).
- In PROD liefern die Lesebefehle leere Listen.

- [ ] **Step 1: Tests:** Titel und Seiten für Block, Titel, Personenfeld und „gelöscht“; Frage mit leerem Titel;
  zweite Antwort → `settled`; Wahl auf Gerät A löst sie auf B (zwei Manager); `restoredFromTrash` und
  `attachment-arrived` kommen einmal an.
- [ ] **Step 2:** FAIL → **Step 3:** umsetzen → **Step 4:** `cargo test -p weile-core -p weile-app` PASS →
  **Step 5: Commit** „Sync: Konflikte und Löschfragen über die App lesen und beantworten“.

### Task 7: Konflikte in der Oberfläche

**Files:** Create `src/components/ConflictDialog.tsx`; modify `src/editor/Editor.tsx`, `src/views/DocumentView.tsx`,
`src/views/PersonView.tsx`, `src/views/SyncView.tsx`, `src/App.tsx`, `src/styles.css`. Test:
`src/components/conflicts.test.tsx`, `e2e/layout.spec.ts`.

- **Dialog** „Auf zwei Geräten geändert“: je Fassung Gerät, Zeitpunkt, Text mit Wortdiff (`wordDiff`) gegen die
  gezeigte, Knopf „Diese Fassung nehmen“ (auch bei der gezeigten). Bei „gelöscht“: „Block löschen“ / „Block
  behalten“. Unten: „Die andere Fassung bleibt in der Historie.“ Mehrere Konflikte einer Notiz: „1 von 3“ mit
  Weiter und Zurück. Escape schließt, ohne zu wählen.
- **In der Notiz:** Strich am Rand des Blocks, klickbar; darüber eine Zeile „{n} Stellen auf zwei Geräten
  geändert“ mit „Ansehen“ (so auch mit der Tastatur erreichbar). Titel- und Personenfeld: Knopf neben dem Feld.
- Vor dem Öffnen `flush`. Nach der Wahl führt der Weg aus Task 4 den Editor nach.
- **Ansicht „Sync“:** Statt der Zahlen eine Liste „Zu entscheiden“; Klick öffnet Notiz oder Person beim Block. Eintrag
  in der Befehlspalette „Konflikte ansehen“, nur wenn es welche gibt.
- Dateien und Tabellen ohne Text zeigen Name bzw. „Tabelle geändert“ statt eines leeren Diffs.

- [ ] **Step 1: Tests:** wählen (beide Seiten), gelöscht, Titel, Personenfeld, mehrere, `settled`, Tastatur und Fokus zurück,
  Weitertippen lässt die Markierung stehen, schmales Fenster (e2e).
- [ ] **Step 2:** FAIL → **Step 3:** umsetzen → **Step 4:** PASS → **Step 5:** Bildschirmfotos hell, dunkel, Englisch ansehen →
  **Step 6: Commit** „Konflikte ansehen und entscheiden“.

### Task 8: Löschfragen

**Files:** Create `src/components/PurgeQuestions.tsx`; modify `src/App.tsx`, `src/views/SyncView.tsx`,
`src/views/DocumentView.tsx`. Test: `src/components/questions.test.tsx`.

- Beim Eintreffen eine Meldung mit „Ansehen“, nie ein Dialog von selbst (10: nichts blockiert).
- Texte: hier vorhanden: „„{title}“ wurde auf {device} endgültig gelöscht. Hier wurde es seitdem bearbeitet.“; hier gelöscht:
  „„{title}“ hast du hier endgültig gelöscht. Auf {device} wurde es seitdem bearbeitet.“ Ohne Titel: „Notiz ohne Titel“ bzw.
  „Person ohne Namen“. Dritte Geräte ohne beides: „wurde auf {device} gelöscht und auf {other} bearbeitet“.
- Knöpfe „Behalten“ und „Endgültig löschen“; Letzterer mit Rückfrage „Das löscht sie auf allen Geräten, samt Historie.“
- In der offenen Notiz steht dieselbe Frage als Hinweis über dem Text.
- Beantwortet das andere Gerät, verschwindet die Frage hier mit „Behalten“ oder „Endgültig gelöscht“ als Meldung.

- [ ] **Step 1: Tests:** alle vier Texte, beide Antworten, Rückfrage, `settled`, Antwort von drüben, Notiz dabei offen.
- [ ] **Step 2:** FAIL → **Step 3:** umsetzen → **Step 4:** PASS → **Step 5: Commit** „Löschfragen beantworten“.

### Task 9: Übrige Hinweise

**Files:** `src/editor/attachments.tsx`, `src/lib/attachments.ts`, `src/views/DocumentView.tsx`, `src/App.tsx`,
`src-tauri/src/lib.rs`. Test: `src/editor/attachments.test.tsx`, `src/views/foreign.test.tsx`.

- **Anhang fehlt noch** (4.8): neuer Befehl `attachment_state(hash) -> 'present' | 'missing'`. Fehlt die Datei: „Wird von
  „{device}“ geladen …“, wenn eine Gegenstelle verbunden ist, sonst „Fehlt noch. Kommt, sobald „{device}“ verbunden ist.“
  Ohne Kopplung der heutige Fehlerzustand. Bei `attachment-arrived` lädt der Block sich neu, ohne die Notiz zu ändern.
- **Aus dem Papierkorb geholt** (4.5): Meldung „„{title}“ ist wieder da, weil sie auf {device} geändert wurde.“ mit „Öffnen“.
- **Zwei Notizen zum Termin** (4.10): neuer Befehl `event_note_siblings(id) -> DocumentMeta[]`; in beiden Notizen „Zu diesem
  Termin gibt es {n} Notizen“ mit Links auf die anderen.

- [ ] **Step 1: Tests** je Punkt (Anhang: fehlt, kommt an, keine Gegenstelle verbunden) → **Step 2:** FAIL → **Step 3:** umsetzen →
  **Step 4:** PASS → **Step 5: Commit** „Hinweise: Anhang lädt, aus dem Papierkorb, zwei Notizen zum Termin“.

### Task 10: Probelauf und Doku

**Files:** `docs/{ARCHITECTURE,UI,OPEN_ITEMS,SYNC_TESTING}.md`, `CHANGELOG.md`, Spec (neuer Abschnitt „Abweichungen in Etappe 4“).

- [ ] **Step 1: Zwei echte Instanzen im Container** (Aufbau wie in 3b): gleichzeitig in derselben Notiz tippen, derselbe Block,
  Verbindung trennen und wieder verbinden, Löschfrage auf beiden Seiten, großer Anhang bei offener Notiz. Fehler zuerst
  beheben.
- [ ] **Step 2: Prüfliste:** Warnung „nicht gleichzeitig bearbeiten“ streichen, neue Schritte für Konflikt, Löschfrage und
  gleichzeitiges Tippen; die wichtigsten mit ★.
- [ ] **Step 3:** Hinweise „Testversion“, die nur den fehlenden Schutz nannten, aus `SyncView` nehmen; dass Sync noch eine
  Testversion ist, bleibt bis Aufgabe 11.
- [ ] **Step 4:** Volle Tests: `cargo test --workspace --locked`, `npm run test:coverage`, `npm run test:e2e`,
  `node scripts/release.mjs check` → PASS. **Step 5: Commit** „Doku: Sync Etappe 4“.

### Task 11: Freigabe in PROD – **erst nach dem Test des Nutzers und seinem ausdrücklichen Ja**

**Files:** `src-tauri/src/env.rs`, `src/views/SyncView.tsx`, `CHANGELOG.md`, `docs/*`.

Voraussetzung: die mit ★ markierten Schritte aus `docs/SYNC_TESTING.md` auf Windows und Mac bestanden, gefundene Fehler behoben.
Diese Aufgabe gehört nicht zum Durchlauf der Aufgaben 1 bis 10.

- [ ] **Step 1:** Tests `prod_is_unavailable` und `ports_differ_per_environment` umstellen (`[true, true, true]`) → FAIL.
- [ ] **Step 2:** `Env::sync_available` entfernt die Ausnahme; Texte „Testversion“ entfallen. Sync bleibt aus, bis man ihn einschaltet.
- [ ] **Step 3:** Prüfen, dass in PROD ohne Einschalten nichts lauscht (vorhandener Test, jetzt für PROD). PASS → **Commit**.

## Nicht in dieser Etappe

- Reparatur Stufe 3 (V4). Wahl je Feld (Abweichung 4). Einstellungen und die Regel „Mail-Eingang nur auf einem Gerät“ (Etappe 5).
