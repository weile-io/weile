# Sync Etappe 2 – Zusammenführen ohne Netz: Implementierungsplan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Zwei oder drei Stores derselben Bibliothek tauschen Änderungspakete aus (in Tests über
Dateien) und zeigen danach denselben Stand – mit Konfliktmarkierung, Papierkorb- und Löschregeln,
Prüfwerten und Eigenschaftstests, aber noch ohne Netz und ohne Oberfläche.

**Architecture:** Jedes Objekt (Block, Blockreihenfolge eines Dokuments, Dokument-Metadaten,
Person) hat einen Versionsgraphen über `bases`. Der aktuelle Stand ist eine deterministische
Funktion der vorhandenen Versionen: Aus den **Köpfen** (nicht abgelösten Versionen) wird mit der
gemeinsamen Basis feldweise (Drei-Wege) bzw. als Baum zusammengeführt. Das Zusammenführen
schreibt **keine** neue Version; die nächste lokale Bearbeitung nennt alle Köpfe als Basis.
Konflikte sind abgeleitete Daten, Löschungen (Grabsteine und Antworten auf Löschabfragen) sind
eigene, synchronisierte Datensätze im Protokoll. Neue Module unter `crates/weile-core/src/sync/`.

**Tech Stack:** Rust, rusqlite 0.43 (bundled), serde/serde_json, sha2 (vorhanden), uuid.

**Spec:** `docs/superpowers/specs/2026-12-21-sync-design.md` (Abschnitte 2, 3, 4.1–4.7, 4.9, 4.12,
7 „Mehr als zwei Geräte“, 12 Prüfwerte, Etappe 2). Aufbauend auf Etappe 1:
`docs/superpowers/plans/2026-12-21-sync-etappe-1-fundament.md`, insbesondere deren Abschnitt
„Nachträge aus der Umsetzung“.

## Abweichungen von der Spec (Entscheidungen dieses Plans, vom Nutzer zu bestätigen)

1. **Kein gespeichertes Zusammenführungs-Ergebnis.** Spec 4.1/4.3 verlangt, das Ergebnis als neue
   Version mit beiden Basen zu speichern. Täten das beide Geräte, entstünden zwei verschiedene
   Zusammenführungs-Versionen, die wieder zusammengeführt werden müssten (Ping-Pong). Stattdessen
   ist der Stand eine Funktion der Köpfe; die nächste Bearbeitung (oder Konfliktauflösung) nennt
   alle Köpfe als Basis. Ergebnis wie gewollt, ohne Zusatzversionen.
2. **Konflikte werden abgeleitet, nicht übertragen.** Aus denselben Versionen berechnet jedes Gerät
   dieselben Konflikte; die Auflösung ist eine normale Version. `sync_conflicts` ist darum eine
   abgeleitete Tabelle (Spec 2 sah sie synchronisiert vor). Gleiches Ziel: gleiche Markierung und
   Auflösung auf allen Geräten.
3. **Personen schon in Etappe 2** (Spec: Etappe 5). Ihre Versionen stehen seit Etappe 1 im
   Protokoll; sie auszulassen hieße, sie später vollständig nachzusenden. Die Regel ist dieselbe
   wie bei Dokument-Metadaten.
4. **Uhr eines Geräts mehr als 1 Tag voraus:** Das Paket wird abgewiesen (Fehler mit
   Gerätename), statt die eigene Uhr mitzuziehen. Die Spec nennt nur einen Hinweis ab einigen
   Minuten (Etappe 3).

## Global Constraints

- Keine sichtbare Änderung in Oberfläche, MCP-Tools oder Export; `src-tauri` bleibt unverändert.
- Keine neuen Crates (auch keine Dev-Abhängigkeiten): Zufall in Tests über einen eigenen
  SplitMix64 mit festem Seed.
- Schema-Version danach: **17** (`crates/weile-core/migrations/0017_sync_merge.sql`).
- HLC wie in Etappe 1: `(wall_ms << 16) | counter`. **Reihenfolge zwischen Versionen** überall
  `(hlc, origin_device, uid)`, höchster Wert = „spätere Fassung“.
- Kausalität **nur** über `bases`, nie über HLC oder `seq`.
- `bases` ist JSON `[["<uid>", <rev>], …]`, sortiert nach `uid`; eine neue lokale Version nennt
  **alle** Köpfe ihres Objekts.
- Kopf: Version V ist abgelöst, wenn eine andere Version desselben Objekts `[V.uid, r]` mit
  `r ≥ V.rev` in `bases` hat. Köpfe = nicht abgelöste Versionen.
- Versionsvektor (`known`) ist JSON-Objekt `{"<device>": <seq>}`. Eine Version ist von einem
  Vektor **gedeckt**, wenn ihr Protokolleintrag `(origin_device, seq)` `seq ≤ known[origin]` hat.
- Protokoll-Arten (`kind`): genau `block`, `structure`, `document`, `person`, `deletion`.
- Fremde Protokolleinträge behalten `(origin_device, seq)` des Ursprungsgeräts.
- Zukunftsgrenze: Ein Paketeintrag mit `wall_ms(hlc) > now + 86_400_000` (1 Tag) lässt das ganze
  Paket scheitern.
- Gerätekennung `""` darf weder exportieren noch in Paketen vorkommen.
- Kommentare und Commit-Nachrichten auf Deutsch. Commits enden mit
  `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>` und
  `Claude-Session: https://claude.ai/code/session_01Ru8SfBwjEUEfNiX5F1V75z`.
- Jede Aufgabe endet mit grünem `cargo test -p weile-core -p weile-mcp`,
  `cargo clippy -p weile-core -p weile-mcp --all-targets -- -D warnings` und
  `cargo fmt -p weile-core -p weile-mcp --check` (`src-tauri` baut im Container nicht).

## Review Focus

1. **Uhr eines Geräts geht vor:** bis 1 Tag angenommen, die eigene Uhr zieht nach; mehr → Paket
   abgewiesen, nichts eingespielt → Tests in Task 6.
2. **Paket mittendrin abgeschnitten** (`limit` trennt Block- und Strukturversion derselben
   Speicherung) oder doppelt bzw. in falscher Reihenfolge eingespielt → Endstand gleich, kein
   Block verloren → Tests in Task 6.
3. **Lange Historie:** Mit tausenden Versionen eines Dokuments bleibt das lokale Speichern schnell
   (Köpfe statt „letzte Version“) → Test in Task 4.
4. **Leere neue Notiz offen, während abgeglichen wird** (Regel 4.9), später gefüllt → sie kommt
   drüben vollständig an, nie leer → Tests in Task 4 und 6.
5. **Endgültig gelöscht, während drüben bearbeitet** – auch wenn nach der Antwort weiter
   bearbeitet wird → nie stilles Löschen einer unbekannten Bearbeitung → Tests in Task 9 und 11.

---

### Task 1: Migration 0017, fremde Protokolleinträge, Prüfhelfer

**Files:**
- Create: `crates/weile-core/migrations/0017_sync_merge.sql`
- Modify: `crates/weile-core/src/db.rs` (Migration eintragen), `crates/weile-core/src/sync/log.rs`,
  `crates/weile-core/src/sync/stamp.rs` (`claim_unassigned`)
- Test: `crates/weile-core/tests/sync_migration.rs`, `crates/weile-core/src/sync/log.rs`

**Interfaces:**
- Produces (Schema):
  - `sync_changes` neu aufgebaut (SQLite kann `CHECK` nicht ändern: neue Tabelle, kopieren, alte
    löschen, umbenennen, Indexe neu), `kind CHECK (kind IN ('block','structure','document','person','deletion'))`,
    sonst wie 0016.
  - `ALTER TABLE document_versions ADD COLUMN known TEXT;` und dasselbe für `person_versions`
    (NULL außer bei Papierkorb-Versionen, Task 4).
  - Tabellen:

```sql
CREATE TABLE sync_deletions (
  uid           TEXT PRIMARY KEY,
  target_kind   TEXT NOT NULL CHECK (target_kind IN ('document','person')),
  target_id     TEXT NOT NULL,
  parent_uid    TEXT,     -- NULL: Grabstein; sonst die Löschung, auf die geantwortet wird
  decision      TEXT CHECK (decision IN ('purge','keep')),
  known         TEXT NOT NULL,
  origin_device TEXT NOT NULL,
  hlc           INTEGER NOT NULL,
  at            INTEGER NOT NULL,
  CHECK ((parent_uid IS NULL) = (decision IS NULL))
);
CREATE INDEX idx_sync_deletions_target ON sync_deletions(target_kind, target_id);
CREATE TABLE sync_held (document_id TEXT PRIMARY KEY);
CREATE TABLE sync_conflicts (
  object_kind TEXT NOT NULL CHECK (object_kind IN ('block','document','person')),
  object_id   TEXT NOT NULL,   -- Dokument- bzw. Personen-ID
  target      TEXT NOT NULL,   -- block: block_id; document: 'title'; person: Feldname
  kind        TEXT NOT NULL CHECK (kind IN ('edit','deleted')),
  winner_uid  TEXT NOT NULL,
  other_uids  TEXT NOT NULL,   -- JSON-Array, sortiert
  PRIMARY KEY (object_kind, object_id, target)
);
```

- Produces (Rust):
  - `ChangeKind::Deletion` (`as_str` = `"deletion"`, `table` = `"sync_deletions"`);
    `ChangeKind` bekommt `Serialize, Deserialize` mit `#[serde(rename_all = "lowercase")]`.
  - `pub(crate) fn log_foreign(tx: &Transaction, origin: &str, seq: i64, kind: ChangeKind, uid: &str,
    rev: i64, hlc: i64) -> Result<()>`: ersetzt einen Eintrag derselben `uid`, fügt
    `(origin, seq)` ein, hebt `sync_seq[origin]` auf `max(alt, seq)`. Ist `(origin, seq)` schon
    mit anderer `uid` belegt → `Error::Invalid`.
  - `pub(crate) fn vector_of(conn: &Connection) -> Result<BTreeMap<String, i64>>` (der bisherige
    Rumpf von `Store::version_vector`, das ihn nun aufruft).
  - `#[doc(hidden)] pub fn Store::sync_invariant_violations(&self) -> Result<Vec<String>>`:
    je eine lesbare Zeile für (a) Version ohne Protokolleintrag, (b) Eintrag ohne Version bzw.
    ohne `sync_deletions`-Zeile, (c) abweichendes `rev`/`hlc`/`kind` zwischen Eintrag und Zeile,
    (d) Gerät mit `sync_seq < MAX(seq)`.
  - `claim_unassigned` ordnet auch `sync_deletions` mit `origin_device = ''` zu.

- [x] **Step 1: Write the failing tests:**
  - `migration_17_keeps_log_and_accepts_deletion_kind` (sync_migration.rs): DB per
    `migrate_to(16)` mit Bestand wie in den Tests zu 0016, dann `migrate` → `sync_changes`
    unverändert (gleiche Zeilen), Einfügen mit `kind = 'deletion'` gelingt, `kind = 'x'` scheitert.
  - `log_foreign_keeps_origin_seq`: Eintrag `("dev-x", 41, …)` → `changes_since("dev-x", 0, 10)`
    liefert `seq == 41`; `version_vector()["dev-x"] == 41`.
  - `log_foreign_replaces_older_revision`: gleiche `uid` mit `seq` 41 und dann 57, `rev` 2 → genau
    ein Eintrag, `seq == 57`, `rev == 2`.
  - `log_foreign_rejects_seq_collision`: `("dev-x", 41)` mit zwei verschiedenen `uid` → zweiter
    Aufruf `Err(Error::Invalid(_))`.
  - `invariants_hold_after_local_writes`: Dokument anlegen, speichern, Titel, Papierkorb,
    Person anlegen → `sync_invariant_violations()` leer; danach per SQL einen Eintrag löschen →
    genau eine Meldung.
- [x] **Step 2: Run** `cargo test -p weile-core --test sync_migration` und
  `cargo test -p weile-core sync::log` → FAIL.
- [x] **Step 3: Implement** Migration, `log_foreign`, `vector_of`, Prüfhelfer, `claim_unassigned`.
- [x] **Step 4: Run** → PASS; alle Prüfungen aus den Global Constraints grün.
- [x] **Step 5: Commit** „Sync: Migration 0017, fremde Protokolleinträge, Prüfhelfer“.

### Task 2: Versionsgraph und feldweises Zusammenführen (reine Funktionen)

**Files:**
- Create: `crates/weile-core/src/sync/dag.rs`, `crates/weile-core/src/sync/fields.rs`
- Modify: `crates/weile-core/src/sync/mod.rs`

**Interfaces:**
- Produces:
  - `pub(crate) struct VersionNode { pub version_id: i64, pub uid: String, pub rev: i64, pub hlc: i64,
    pub origin: String, pub bases: Vec<(String, i64)> }` mit
    `fn order_key(&self) -> (i64, &str, &str)` = `(hlc, origin, uid)`.
  - `pub(crate) fn parse_bases(json: &str) -> Result<Vec<(String, i64)>>`;
    `pub(crate) fn bases_json(heads: &[(&str, i64)]) -> String` (sortiert nach `uid`, leer `[]`;
    ersetzt `log::bases_json`).
  - `pub(crate) fn heads(nodes: &[VersionNode]) -> Vec<&VersionNode>`, aufsteigend nach
    `order_key`.
  - `pub(crate) fn common_base<'a>(nodes: &'a [VersionNode], heads: &[&VersionNode]) ->
    Option<&'a VersionNode>`.
  - `pub(crate) struct Side<'a> { pub uid: &'a str, pub key: (i64, &'a str, &'a str),
    pub fields: &'a BTreeMap<String, Value> }`
  - `pub(crate) struct FieldConflict { pub field: String, pub winner: String, pub others: Vec<String> }`
  - `pub(crate) fn merge_fields(base: Option<&BTreeMap<String, Value>>, heads: &[Side]) ->
    (BTreeMap<String, Value>, Vec<FieldConflict>)`

**Regeln, die Signatur und Tests nicht festlegen:**
- Vorfahren einer Version: sie selbst und transitiv alle `bases`, die lokal vorhanden sind
  (fehlende werden übersprungen). Eine Kante `(u, r)` mit `r <` aktuellem `rev` von `u` zeigt auf
  einen überschriebenen Stand: `u` selbst zählt dann **nicht** als Vorfahre, wohl aber die
  Vorfahren von `u`.
- `common_base`: Schnittmenge der Vorfahren aller Köpfe; davon die, die kein Vorfahre einer
  anderen gemeinsamen sind; bei mehreren die mit größtem `order_key`. Bei einem Kopf: `None`
  (nicht gebraucht).
- `merge_fields`, je Schlüssel aus der Vereinigung aller Schlüssel: Basiswert `b` (fehlt =
  `None`); geändert haben die Köpfe, deren Wert ≠ `b` (ohne Basis: alle). Keiner → `b`. Alle
  Änderungen gleich → dieser Wert. Sonst gewinnt der geänderte Kopf mit größtem `key`, und es
  entsteht ein `FieldConflict` (`others` sortiert). Ein fehlender Wert beim Gewinner heißt:
  Schlüssel fehlt im Ergebnis.

- [x] **Step 1: Write the failing tests** (`#[cfg(test)]` in beiden Dateien):
  - `single_chain_has_one_head`; `fork_has_two_heads_sorted_by_key`.
  - `base_covering_old_revision_keeps_head`: A rev 2, B mit `bases [[A,1]]` → beide Köpfe.
  - `common_base_of_fork_is_fork_point`; `common_base_skips_overwritten_revision`: A (rev 2,
    Basis P), B (Basis `[[A,1]]`) → gemeinsame Basis P.
  - `criss_cross_picks_highest_key`.
  - `merge_takes_one_sided_changes`: Basis `{a:1,b:1}`, Köpfe `{a:2,b:1}` und `{a:1,b:3}` →
    `{a:2,b:3}`, keine Konflikte.
  - `merge_equal_changes_no_conflict`; `merge_different_changes_higher_key_wins_with_conflict`
    (Konflikt nennt Feld, Gewinner, die anderen).
  - `merge_removed_key`: Basis `{a:1}`, Köpfe `{}` und `{a:1}` → `{}`.
  - `merge_without_base_treats_all_as_changed`.
  - `merge_three_heads`: zwei gleiche und ein abweichender Wert → Gewinner nach `key`, Konflikt.
- [x] **Step 2: Run** `cargo test -p weile-core sync::dag sync::fields` → FAIL.
- [x] **Step 3: Implement**; `log::bases_json` entfernen und die vier Aufrufer auf
  `dag::bases_json` umstellen (gleiches Ergebnis für einen Kopf).
- [x] **Step 4: Run** → PASS, Global-Constraints-Prüfungen grün.
- [x] **Step 5: Commit** „Sync: Köpfe, gemeinsame Basis, feldweises Zusammenführen“.

### Task 3: Blockreihenfolge zusammenführen (reine Funktion)

**Files:**
- Create: `crates/weile-core/src/sync/tree.rs`
- Modify: `crates/weile-core/src/sync/mod.rs`

**Interfaces:**
- Consumes: `StructureNode` (model.rs).
- Produces: `pub(crate) struct TreeSide<'a> { pub key: (i64, &'a str, &'a str), pub tree: &'a [StructureNode] }`,
  `pub(crate) fn merge_structure(base: Option<&[StructureNode]>, heads: &[TreeSide],
  present: &BTreeSet<String>) -> Vec<StructureNode>`.

**Algorithmus** (Position eines Knotens = `(Elternteil oder "", vorheriges Geschwister oder "")`;
„H hat n geändert“ = kein `base`, oder n nicht in `base`, oder Elternteil in H ≠ Elternteil in
`base`, oder n gehört nicht zur längsten gemeinsamen Teilfolge (LCS) der Geschwisterlisten unter
diesem Elternteil – `base`-Liste beschränkt auf Knoten mit demselben Elternteil in H, H-Liste
beschränkt auf Knoten mit demselben Elternteil in `base`; bei mehreren LCS gilt die mit der
lexikografisch kleinsten Folge von `base`-Indizes. So gilt ein Nachbar, dessen Vorgänger sich nur
durch eine fremde Verschiebung ändert, nicht als geändert. Nachtrag während der Umsetzung,
Ruling R3 im Ledger):

1. Köpfe aufsteigend nach `key`; der letzte ist der **Primärkopf**. Ergebnis R = Baum des
   Primärkopfs.
2. Knoten nicht in `present` aus R entfernen; ihre Kinder rücken an ihre Stelle.
3. Für jeden anderen Kopf H aufsteigend, für jeden Knoten n von H in Vorordnung, n ∈ `present`:
   überspringen, wenn n ∈ R und (H hat n nicht geändert oder der Primärkopf hat n geändert).
   Sonst n (mit seinem Teilbaum in R, falls vorhanden) einsetzen:
   - Elternteil = Elternteil in H, falls in R und nicht im Teilbaum von n; sonst: ist n schon in
     R → n bleibt, wo es ist; sonst oberste Ebene.
   - Stelle: hinter dem nächsten vorherigen Geschwister s von n in H, das in R unter demselben
     Elternteil steht, nicht im Teilbaum von n liegt und in R dieselbe Position hat wie in H;
     gibt es keines, als erstes Kind.
4. Knoten aus `present`, die danach in R fehlen, nach ID sortiert ans Ende der obersten Ebene.

- [x] **Step 1: Write the failing tests** (Bäume als kompakte Hilfsfunktion `t("A,B{C},D")`):
  - `single_head_filters_absent_and_appends_missing`: Kopf `A,B`, present `{A,C}` → `A,C`.
  - `insertions_from_both_sides_survive`: Basis `A,B`; `A,X,B` (1) und `A,B,Y` (2) → `A,X,B,Y`.
  - `same_spot_inserts_ordered_by_key`: Basis `A`; `A,X` (1), `A,Y` (2) → `A,X,Y`.
  - `move_on_one_side_kept`: Basis `A,B,C`; `C,A,B` (2) und `A,B,C,D` (1) → `C,A,B,D`; und mit
    vertauschten Schlüsseln ebenfalls `C,A,B,D`.
  - `both_move_same_block_higher_key_wins`: Basis `A,B,C`; `C,A,B` (1), `A,C,B` (2) → `A,C,B`;
    Schlüssel vertauscht → `C,A,B`.
  - `deleted_parent_promotes_children`: Kopf `P{K1,K2},Q`, present ohne P → `K1,K2,Q`.
  - `move_into_own_subtree_is_skipped`: Basis `A,B,C{D}`; `B,C{D{A}}` (2), `A{C{D}},B` (1) →
    `B,C{D{A}}`.
  - `kept_block_missing_in_primary_is_reinserted`: Basis `A,B,C`; `A,C` (2), `A,B,C` (1),
    present `{A,B,C}` → `A,B,C`.
  - `result_is_independent_of_head_input_order`: dieselben Köpfe in anderer Reihenfolge
    übergeben → gleiches Ergebnis.
- [x] **Step 2: Run** `cargo test -p weile-core sync::tree` → FAIL.
- [x] **Step 3: Implement.**
- [x] **Step 4: Run** → PASS, Global-Constraints-Prüfungen grün.
- [x] **Step 5: Commit** „Sync: Blockreihenfolge drei-Wege zusammenführen“.

### Task 4: Lokales Schreiben auf Köpfen, Papierkorb-Vektor, leere Notizen zurückhalten

**Files:**
- Modify: `crates/weile-core/src/store.rs` (`write_block_version`, `write_structure_version`,
  `write_document_version`, `create_document`, `create_topic`, `save_document`, `set_title`,
  `purge_rows`), `crates/weile-core/src/people.rs` (`write_version`),
  `crates/weile-core/src/sync/dag.rs`
- Create: `crates/weile-core/src/sync/held.rs`
- Test: `crates/weile-core/src/sync/held.rs`, `crates/weile-core/src/sync/log.rs`

**Interfaces:**
- Consumes: `heads`, `bases_json` (Task 2).
- Produces:
  - `pub(crate) fn load_nodes(conn: &Connection, kind: ChangeKind, object_id: &str,
    block_id: Option<&str>) -> Result<Vec<VersionNode>>` (in `dag.rs`; `object_id` =
    Dokument- bzw. Personen-ID, `block_id` nur bei `Block`).
  - Jede `write_*`-Funktion: `bases` = alle Köpfe des Objekts. Zusammenfassen nur, wenn es genau
    einen Kopf gibt, dieser vom eigenen Gerät stammt und die bisherigen Bedingungen gelten
    (Fenster, Agent, nicht `delete`, gleicher Papierkorb-Zustand).
  - Neue Dokument- bzw. Personenversion mit `deleted_at = Some(t)`, deren Köpfe alle ein anderes
    `deleted_at` haben → `known = vector_of(tx)` als JSON; sonst `known` NULL.
  - `pub(crate) fn hold(tx: &Transaction, doc: &str) -> Result<()>` (in `create_document`) und
    `pub(crate) fn release_if_content(tx: &Transaction, stamper: &Stamper, doc: &str) -> Result<()>`:
    ist `doc` in `sync_held` und `never_had_content` falsch → Zeile löschen und **jede** Version
    des Dokuments (Block, Struktur, Dokument) in der Reihenfolge `(hlc, kind, version_id)` mit
    unverändertem `rev`/`hlc` neu protokollieren (`log_change`, also neue, höhere `seq`).
    Aufgerufen am Ende von `save_document`, `set_title` und `create_topic`.
  - `purge_rows` löscht auch die `sync_held`-Zeile. `never_had_content` wird `pub(crate)`.

- [x] **Step 1: Write the failing tests:**
  - `new_version_names_all_heads`: Block speichern; per SQL eine zweite Blockversion mit fremdem
    Gerät, `bases` = erste, samt `log_foreign` einfügen und eine dritte daneben (gleiche Basis);
    dann lokal speichern → neue Version, `bases` nennt beide fremden Versionen, sortiert.
  - `no_coalescing_with_several_heads`: wie oben, dann zweimal innerhalb von 30 s speichern →
    die erste Speicherung legt eine neue Zeile an (Basis: beide Köpfe, kein Zusammenfassen mit
    einem der Köpfe), die zweite fasst mit dieser zusammen: genau eine neue Zeile, `rev == 2`.
  - `trash_records_known_vector`: `trash` → neueste Dokumentversion hat `known` ==
    `version_vector()` vor dem Aufruf; `restore` → neue Version mit `known` NULL. Dasselbe für
    `trash_person`.
  - `new_empty_document_is_held_until_content`: `create_document` → in `sync_held`; Speichern
    eines leeren Absatzes → noch gehalten; Speichern mit Text → nicht mehr gehalten, und jede
    `uid` des Dokuments hat einen Eintrag mit `seq` > höchstem `seq` vor dem Text-Speichern.
  - `topic_with_title_is_not_held`; `discard_if_empty_clears_held_row`.
  - `save_stays_fast_with_long_history`: Dokument mit 2 000 Struktur- und 2 000 Blockversionen
    (mit `with_coalesce_ms(0)` abwechselnd einen zweiten Block anlegen und löschen), danach
    100 Textänderungen speichern → unter 5 s (Debug-Build).
- [x] **Step 2: Run** `cargo test -p weile-core sync::held sync::log` → FAIL.
- [x] **Step 3: Implement.**
- [x] **Step 4: Run** → PASS, Global-Constraints-Prüfungen grün (alle Tests aus Etappe 1 bleiben
  grün).
- [x] **Step 5: Commit** „Sync: lokales Schreiben auf allen Köpfen, Papierkorb-Vektor, leere
  Notizen zurückhalten“.

### Task 5: Fremde Versionen speichern und Dokumente zusammenführen (Regeln 4.1–4.4)

**Files:**
- Create: `crates/weile-core/src/sync/record.rs`, `crates/weile-core/src/sync/materialize.rs`
- Modify: `crates/weile-core/src/sync/mod.rs`, `crates/weile-core/src/store.rs`
  (`reindex_document` → `pub(crate)`)
- Test: `crates/weile-core/src/sync/materialize.rs`

**Interfaces:**
- Produces:
  - `#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)] pub struct PackageEntry {
    pub origin_device: String, pub seq: i64, pub kind: ChangeKind, pub uid: String, pub rev: i64,
    pub hlc: i64, pub record: serde_json::Value }`.
  - `record` = die Spalten der Zeile außer `version_id`, `uid`, `origin_device`, `hlc`, `rev`
    (die stehen im Eintrag), Namen wie in der Tabelle; `bases` und `known` als JSON-Werte, nicht
    als Text. `block`: `document_id, block_id, op, type, props, content, valid_from, last_edit,
    by_agent, bases`; `structure`: `document_id, structure, valid_from, last_edit, by_agent, bases`;
    `document`: `document_id, title, anchor_at, anchor_tz, kind, deleted_at, valid_from,
    last_edit, bases, known`; `person`: `person_id, data, deleted_at, valid_from, last_edit, bases,
    known`; `deletion`: `target_kind, target_id, parent_uid, decision, known, at`.
  - `pub(crate) fn read_entry(conn: &Connection, change: &ChangeEntry) -> Result<PackageEntry>`.
  - `pub(crate) enum Stored { New, Replaced, Ignored }`;
    `pub(crate) fn store_foreign(tx: &Transaction, e: &PackageEntry) -> Result<Stored>`: unbekannte
    `uid` → Zeile einfügen (lokale `version_id`); bekannte mit kleinerem `rev` → Zeile
    aktualisieren; sonst `Ignored`. Danach `log_foreign`. Fehlende oder falsch getypte Felder →
    `Error::Invalid`.
  - `pub(crate) struct Materialized { pub restored_from_trash: bool, pub removed: bool }`;
    `pub(crate) fn materialize_document(tx: &Transaction, doc: &str) -> Result<Materialized>`
    (Felder bleiben in dieser Aufgabe `false`; Task 7 und 9 füllen sie).
  - `pub(crate) fn affected_targets(entries: &[PackageEntry]) -> (BTreeSet<String>, BTreeSet<String>)`
    (Dokumente, Personen).

**`materialize_document` in dieser Reihenfolge:**
1. Metadaten: Köpfe der Dokumentversionen, Felder `title, anchor_at, anchor_tz, kind, deleted_at`
   mit `merge_fields`; Konflikt nur für `title` in `sync_conflicts` (`object_kind 'document'`,
   `target 'title'`, `kind 'edit'`). Keine Dokumentversion → Zustandszeilen des Dokuments
   entfernen und zurück.
2. Je `block_id`: Köpfe; nur `delete`-Köpfe → Block fehlt. Sonst `merge_fields` über die
   Nicht-`delete`-Köpfe mit Feldern `type`, `content` (NULL → `null`) und `props.<Schlüssel>`;
   jedes Feld-Konfliktergebnis ergibt **eine** Zeile `('block', doc, block_id, 'edit')`; gibt es
   daneben `delete`-Köpfe, stattdessen `kind 'deleted'` mit dem größten `delete`-Kopf in
   `other_uids`. `props`/`content` kanonisch über `blocks::canonical`.
3. Struktur: `merge_structure` über die Strukturköpfe mit gemeinsamer Basis, `present` = Blöcke
   aus Schritt 2. Für Blöcke aus `present`, die in keinem Strukturkopf stehen (Regel 4.2: die
   löschende Seite schrieb den einzigen Kopf), kommt zusätzlich je die Strukturversion mit
   größtem `order_key` hinzu, die den Block enthält (ohne Doppelte), mit Schlüssel
   `(i64::MIN, "", uid)`, damit sie vor allen echten Köpfen verarbeitet wird und nie Primärkopf
   ist (Nachtrag, Ruling R4).
4. Zustand schreiben: `documents` anlegen bzw. aktualisieren (`created_at` = kleinstes
   `valid_from` der Dokumentversionen, `updated_at` = größtes `last_edit` aller Versionen des
   Dokuments, `agent_created` beim Anlegen 0, sonst unverändert), `blocks` und
   `document_structure` ersetzen, dann `reindex_document` und `reindex_linking`.
5. `sync_conflicts` des Dokuments vorher löschen und neu schreiben.

- [x] **Step 1: Write the failing tests.** Hilfsfunktionen im Testmodul: `twin(a, dir, "dev-b")`
  (Sicherung von A per `backup_now`, Kopie mit `Store::open(..).with_device(..)` öffnen) und
  `pull(from, to)` (alle Einträge von `from`, die `to` nicht hat, per `read_entry` →
  `store_foreign`, danach `materialize_document` für alle betroffenen Dokumente, eine
  Transaktion). A mit `with_device("dev-a")`, `ensure_library_id` vor `twin`.
  - `fast_forward_edit_arrives`: A ändert einen Block, `pull(A,B)` → `B.get_document` ==
    `A.get_document`.
  - `new_document_arrives`: neues Dokument mit Text auf A → B hat es, `created_at` = erstes
    `valid_from`, Suche auf B findet den Text, Aufgaben erscheinen in `list_tasks`.
  - `concurrent_edits_of_different_blocks_both_survive`.
  - `checked_and_text_changes_merge_without_conflict`: A hakt eine Aufgabe ab (`props.checked`),
    B ändert ihren Text; gegenseitig `pull` → beides gilt, keine Zeile in `sync_conflicts`.
  - `concurrent_text_edits_conflict_higher_hlc_wins`: beide ändern denselben Text verschieden →
    auf beiden derselbe Text (der mit größerem `(hlc, origin, uid)`), auf beiden dieselbe
    Konfliktzeile.
  - `same_content_is_no_conflict`.
  - `deleted_vs_edited_block_keeps_block`: A löscht Block, B bearbeitet ihn → Block bleibt auf
    beiden, an Bs Stelle, Konflikt `deleted`.
  - `structure_inserts_from_both_sides_survive`.
  - `title_conflict_marked_anchor_not`: Titel und Zeitpunkt auf beiden verschieden geändert →
    nur eine Konfliktzeile (`title`), Zeitpunkt nach HLC.
  - `edit_on_overwritten_revision_is_concurrent`: A schreibt Text (rev 1), `pull(A,B)`, B hakt ab,
    A ändert den Text im Fenster weiter (rev 2); gegenseitig `pull` → Konflikt `edit` am Block
    (Spec 2: Basis rev 1 ist nebenläufig zu rev 2).
  - `pull_order_does_not_matter`: zwei Zwillinge C und D von A; Änderungen auf A und B; C zieht
    erst A dann B, D erst B dann A → gleiche Dokumente und Konflikte.
- [x] **Step 2: Run** `cargo test -p weile-core sync::materialize` → FAIL.
- [x] **Step 3: Implement.**
- [x] **Step 4: Run** → PASS, Global-Constraints-Prüfungen grün.
- [x] **Step 5: Commit** „Sync: fremde Versionen speichern, Dokumente zusammenführen“.

### Task 6: Änderungspakete exportieren und einspielen

**Files:**
- Create: `crates/weile-core/src/sync/package.rs`
- Modify: `crates/weile-core/src/sync/mod.rs`, `crates/weile-core/src/lib.rs` (Re-Exporte)
- Test: `crates/weile-core/tests/sync_exchange.rs`

**Interfaces:**
- Consumes: `read_entry`, `store_foreign`, `materialize_document`, `affected_targets` (Task 5).
- Produces:
  - `#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)] pub struct ChangePackage {
    pub format: u32, pub schema_version: i64, pub library_id: String, pub from_device: String,
    pub covers: BTreeMap<String, i64>, pub entries: Vec<PackageEntry> }`, `format` = 1;
    `fn write_to(&self, dir: &Path) -> Result<PathBuf>` (Datei `<uuid v7>.json`, über `.tmp` +
    `rename`), `fn read_from(path: &Path) -> Result<ChangePackage>`.
  - `#[derive(Debug, Default, Clone, PartialEq)] pub struct ImportReport { pub applied: usize,
    pub ignored: usize, pub documents: Vec<String>, pub people: Vec<String>,
    pub restored_from_trash: Vec<SyncObject>, pub removed: Vec<SyncObject> }`.
  - `#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
    #[serde(tag = "kind", content = "id", rename_all = "lowercase")]
    pub enum SyncObject { Document(String), Person(String) }`.
  - `Store::export_changes(&self, known: &BTreeMap<String, i64>, limit: usize) ->
    Result<ChangePackage>`: Geräte in sortierter Reihenfolge, je Gerät Einträge mit
    `seq > known[gerät]` (fehlend = 0) aufsteigend, insgesamt höchstens `limit`. Einträge der
    Arten `block`/`structure`/`document` eines Dokuments in `sync_held` werden übersprungen.
    `covers[gerät]` = höchstes betrachtete `seq` (auch übersprungene), nur für Geräte mit
    mindestens einem betrachteten Eintrag. Eigenes Gerät `""` → `Error::Invalid`.
  - `Store::import_changes(&mut self, pkg: &ChangePackage, now: i64) -> Result<ImportReport>`:
    eine Transaktion; abgewiesen (`Error::Invalid`, nichts geändert) bei anderem `format`,
    anderem `schema_version` (`db::SCHEMA_VERSION`), anderer `library_id`, `from_device` = eigenes
    Gerät oder `""`, Eintrag mit `origin_device ""`, `hlc < 0` oder über der Zukunftsgrenze.
    Danach `sync_seq[g] = max(alt, covers[g])`, Uhr per `Clock::observe` auf den größten `hlc`,
    betroffene Dokumente zusammenführen, `documents`/`people` im Bericht sortiert. Einträge der
    Arten `person` und `deletion` werden schon gespeichert, wirken aber erst ab Task 8 bzw. 9.
- Re-Export in `lib.rs`: `ChangePackage`, `PackageEntry`, `ImportReport`, `SyncObject`.

- [x] **Step 1: Write the failing tests** (Hilfen `twin` wie in Task 5, `sync(a, b)` =
  `b.import_changes(&a.export_changes(&b.version_vector()?, usize::MAX)?, now)`):
  - `roundtrip_via_folder`: Paket mit `write_to` in einen Temp-Ordner, `read_from`, einspielen →
    gleiche Dokumente.
  - `import_is_idempotent`: dasselbe Paket zweimal → zweites Mal `applied == 0`, Stand gleich;
    älteres Paket nach neuerem → Stand des neueren bleibt.
  - `limit_cut_converges`: A speichert ein Dokument mit 3 Blöcken; Pakete mit `limit` 1 bis zum
    Ende einspielen → nach jedem Paket `sync_invariant_violations()` leer, am Ende gleiches
    Dokument.
  - `forwarding_reaches_third_store`: A → B → C, C kennt A's Änderung; `C.version_vector()["dev-a"]`
    == `A.version_vector()["dev-a"]`.
  - `rejects_foreign_library`, `rejects_schema_mismatch`, `rejects_own_package`,
    `export_requires_device`.
  - `rejects_clock_far_ahead`: Paket, dessen einer Eintrag `hlc = (now + 2 Tage) << 16` hat →
    `Err`, B unverändert (gleiches `version_vector`).
  - `accepts_clock_slightly_ahead_and_observes`: Eintrag 1 Stunde voraus → angenommen; danach
    lokale Änderung auf B mit `now` → deren `hlc` größer als der empfangene.
  - `held_document_is_skipped_but_covered`: leeres neues Dokument auf A, `sync(A,B)` → B kennt es
    nicht, `B.version_vector()["dev-a"]` == As Wert; Text auf A speichern, `sync(A,B)` → B hat
    das Dokument vollständig (gleich `A.get_document`, gleiche Anzahl Versionen).
  - `seq_collision_is_rejected`: Paket mit einem Eintrag, dessen `(origin, seq)` bei B schon mit
    anderer `uid` steht → `Err`.
- [x] **Step 2: Run** `cargo test -p weile-core --test sync_exchange` → FAIL.
- [x] **Step 3: Implement.**
- [x] **Step 4: Run** → PASS, Global-Constraints-Prüfungen grün.
- [x] **Step 5: Commit** „Sync: Änderungspakete exportieren und einspielen“.

### Task 7: Papierkorb gegen Bearbeitung (4.5), Konflikte lesen und auflösen

**Files:**
- Create: `crates/weile-core/src/sync/conflicts.rs`
- Modify: `crates/weile-core/src/sync/materialize.rs`, `crates/weile-core/src/lib.rs`
- Test: `crates/weile-core/tests/sync_exchange.rs`

**Interfaces:**
- Produces:
  - Regel 4.5 in `materialize_document`: Ergibt Schritt 1 `deleted_at = Some(t)`, sei X die
    Dokumentversion mit `deleted_at = t` und `known` nicht NULL mit größtem `order_key` (keine →
    Regel greift nicht). Gibt es eine Version des Dokuments (Block, Struktur oder Dokument mit
    `deleted_at` NULL) mit `origin ≠ X.origin`, die von `X.known` **nicht** gedeckt ist →
    `deleted_at = None`. `restored_from_trash = true`, wenn die `documents`-Zeile vorher
    `deleted_at` gesetzt hatte und jetzt nicht; `import_changes` übernimmt das in
    `ImportReport::restored_from_trash`.
  - `#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)] pub struct SyncConflict {
    pub object_kind: String, pub object_id: String, pub target: String, pub kind: String,
    pub winner_uid: String, pub other_uids: Vec<String> }` (Werte wie in `sync_conflicts`).
  - `Store::sync_conflicts(&self) -> Result<Vec<SyncConflict>>`, sortiert nach
    `(object_kind, object_id, target)`.
  - `Store::resolve_conflict(&mut self, c: &SyncConflict, pick_uid: &str, now: i64) -> Result<()>`:
    `pick_uid` muss `winner_uid` oder in `other_uids` sein, sonst `Error::Invalid`. Schreibt eine
    **neue** Version (nie zusammengefasst) mit `bases` = alle Köpfe des Objekts: Block → Inhalt
    der gewählten Version (ist sie `delete`, eine `delete`-Version); Titel → Metadaten wie
    zusammengeführt, `title` aus der gewählten Version. Danach `materialize_document`. Personen
    folgen in Task 8.

- [x] **Step 1: Write the failing tests:**
  - `trash_vs_concurrent_edit_restores`: A legt in den Papierkorb, B bearbeitet offline; beide
    `sync` → auf beiden nicht im Papierkorb; Bericht auf A enthält das Dokument in
    `restored_from_trash`, auf B nicht.
  - `trash_after_seeing_edit_stays_trashed`: B bearbeitet, `sync(B,A)`, dann A Papierkorb,
    `sync(A,B)` → auf beiden im Papierkorb.
  - `both_trash_stays_trashed`.
  - `resolve_block_conflict_everywhere`: Konflikt wie in Task 5, auf A die unterlegene Fassung
    wählen, `sync` beidseitig → beide zeigen sie, `sync_conflicts()` auf beiden leer.
  - `resolve_deleted_conflict_with_delete_removes_block`.
  - `resolve_title_conflict`.
  - `resolve_rejects_foreign_uid`.
- [x] **Step 2: Run** `cargo test -p weile-core --test sync_exchange` → neue Tests FAIL.
- [x] **Step 3: Implement.**
- [x] **Step 4: Run** → PASS, Global-Constraints-Prüfungen grün.
- [x] **Step 5: Commit** „Sync: Papierkorb gegen Bearbeitung, Konflikte auflösen“.

### Task 8: Personen zusammenführen (4.7 ohne Löschen)

**Files:**
- Modify: `crates/weile-core/src/sync/materialize.rs`, `crates/weile-core/src/sync/package.rs`,
  `crates/weile-core/src/sync/conflicts.rs`, `crates/weile-core/src/people.rs` (`write_row` und
  abgeleitete Spalten für den Aufruf aus `materialize_person` nutzbar machen)
- Test: `crates/weile-core/tests/sync_exchange.rs`

**Interfaces:**
- Produces: `pub(crate) fn materialize_person(tx: &Transaction, id: &str) -> Result<Materialized>`:
  Felder = Schlüssel des gespeicherten `data`-JSON plus `deleted_at`; `merge_fields`; Konflikt je
  Datenfeld (`object_kind 'person'`, `target` = Feldname), nicht für `deleted_at`. Regel 4.5
  sinngemäß mit Personenversionen. Zustand in `people` schreiben (`created_at` = kleinstes
  `valid_from`, `updated_at` = größtes `last_edit`), danach `reindex_mentions`.
  `import_changes` ruft es für alle betroffenen Personen auf; `resolve_conflict` kann Personenfelder.

- [x] **Step 1: Write the failing tests:**
  - `person_arrives_and_mentions_resolve`: Person auf A, Dokument mit Erwähnung auf A → auf B
    `get_person` gleich und `document_people` nennt sie.
  - `person_fields_merge`: A ändert Firma, B ändert Telefon → beides.
  - `person_field_conflict_marked_and_resolved`.
  - `person_trash_vs_edit_restores`.
- [x] **Step 2: Run** → neue Tests FAIL.
- [x] **Step 3: Implement.**
- [x] **Step 4: Run** → PASS, Global-Constraints-Prüfungen grün.
- [x] **Step 5: Commit** „Sync: Personen feldweise zusammenführen“.

### Task 9: Grabsteine und Löschabfragen (4.6, 4.7)

**Files:**
- Create: `crates/weile-core/src/sync/deletion.rs`
- Modify: `crates/weile-core/src/store.rs` (`purge`, `empty_trash`), `crates/weile-core/src/people.rs`
  (`purge_person`), `crates/weile-core/src/sync/materialize.rs`, `crates/weile-core/src/sync/package.rs`,
  `crates/weile-core/src/lib.rs`
- Test: `crates/weile-core/tests/sync_deletion.rs`

**Interfaces:**
- Produces:
  - Endgültiges Löschen (`purge`, `empty_trash`, `purge_person`) schreibt vorher einen Grabstein:
    neue Zeile in `sync_deletions` (`parent_uid`/`decision` NULL, `known` = `vector_of` vor dem
    Löschen, `hlc` = `stamper.next(now)`, `at` = `now`) und `log_change(…, Deletion, uid, 1, hlc)`.
    Kein Grabstein für Dokumente in `sync_held`. `purge`, `empty_trash` und `purge_person`
    bekommen dafür einen Parameter `now: i64`. Aufrufer anpassen: Tests, `weile-mcp` und die drei
    Stellen in `src-tauri/src/lib.rs` (`purge`, `empty_trash`, `purge_person`, mit `now()` wie die
    übrigen Befehle dort). `src-tauri` baut im Container nicht: die Stellen im Report nennen.
  - `pub(crate) enum DeletionState { Alive, Deleted { covered: BTreeMap<String, i64>,
    head_uid: String } }`; `pub(crate) fn deletion_state(conn: &Connection, target: &SyncObject)
    -> Result<DeletionState>`: alle Datensätze des Ziels nach `(hlc, origin_device, uid)`;
    Grabstein: aus `Alive` → `Deleted{known, uid}`, aus `Deleted` → `covered ∪= known`,
    `head = uid`. Antwort nur, wenn `parent_uid` == aktueller `head_uid` (sonst ignoriert):
    `purge` → `covered ∪= known`, `head = uid`; `keep` → `Alive`. (`∪` = je Gerät Maximum.)
  - Am Anfang von `materialize_document`/`materialize_person`: bei `Deleted` → Versionen des
    Ziels in gedeckte und ungedeckte teilen. Keine ungedeckten → alle Versionen, ihre
    Protokolleinträge und alle Zustands- und abgeleiteten Zeilen löschen (wie `purge_rows`
    bzw. `purge_person`, `sync_deletions` bleibt), `removed = true`. Ungedeckte und keine gedeckten
    → nur Zustandszeilen entfernen (Versionen bleiben, Ziel nicht sichtbar). Sonst normal
    zusammenführen (Ziel sichtbar, Frage offen).
  - `import_changes`: Einträge der Art `deletion` per `store_foreign`; ihr Ziel zählt als
    betroffen; nach dem Commit bei `removed` `erase_deleted` (kein `gc_attachments`, das kommt mit
    Etappe 3). `ImportReport::removed` gefüllt.
  - `#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)] pub struct PurgeQuestion {
    pub target: SyncObject, pub title: String, pub deletion_uid: String, pub deleted_by: String,
    pub edited_by: Vec<String>, pub present_here: bool }`;
    `Store::purge_questions(&self) -> Result<Vec<PurgeQuestion>>`: Ziele im Zustand `Deleted`
    mit ungedeckten Versionen; `title` aus der neuesten Dokumentversion bzw. Anzeigename der
    neuesten Personenversion; `deleted_by` = Gerät des `head`; `edited_by` = Geräte der
    ungedeckten Versionen, sortiert.
  - `Store::answer_purge_question(&mut self, q: &PurgeQuestion, keep: bool, now: i64) -> Result<()>`:
    `q.deletion_uid` muss der aktuelle `head_uid` sein, sonst `Error::Invalid`; schreibt die
    Antwort (`parent_uid` = `q.deletion_uid`, `known` = `vector_of`), protokolliert, führt das
    Ziel zusammen.
  - `Store::wanted_objects(&self) -> Result<Vec<SyncObject>>`: Ziele mit einer Version, deren
    `bases` eine lokal unbekannte `uid` nennen, oder Dokumente mit Block-/Strukturversionen ohne
    Dokumentversion; ohne Ziele mit offener Löschabfrage. Sortiert.
  - `Store::export_objects(&self, objects: &[SyncObject]) -> Result<ChangePackage>`: alle
    Versionen und Löschdatensätze dieser Ziele, `covers` leer.
  - `#[doc(hidden)] pub fn Store::deletion_covers(&self, target: &SyncObject, origin: &str,
    seq: i64) -> Result<bool>`.
  - Re-Export `PurgeQuestion`.

- [x] **Step 1: Write the failing tests** (`tests/sync_deletion.rs`, Hilfen wie in Task 6):
  - `purge_writes_tombstone`: `purge` → eine Zeile in `sync_deletions` mit `known` = Vektor
    vorher; `empty_trash` mit 2 Dokumenten → 2; `purge_person` → 1; leeres gehaltenes Dokument
    in den Papierkorb und `purge` → keine.
  - `purge_without_concurrent_edit_deletes_on_peer`: `sync` → auf B weg, keine Frage,
    `ImportReport::removed` nennt es, keine Version des Dokuments mehr in B.
  - `purge_vs_edit_asks_on_both_devices`: A löscht endgültig, B bearbeitet offline; beidseitig
    `sync` → beide haben eine Frage zum selben `deletion_uid`; auf B `present_here` und
    `get_document` gelingt, auf A nicht.
  - `answer_purge_deletes_everywhere`: B antwortet „Endgültig löschen“, `sync` → auf beiden weg,
    keine Frage.
  - `answer_keep_restores_with_full_history`: A antwortet „Behalten“, `sync`; dann
    `A.import_changes(&B.export_objects(&A.wanted_objects()?)?)` → A's Dokument gleich B's, gleiche
    Zahl Versionen (`history`, `block_history`), `wanted_objects()` leer.
  - `first_answer_wins`: beide antworten offline verschieden; `sync` → auf beiden gilt die
    Antwort mit kleinerem `(hlc, origin, uid)`, gleicher Stand.
  - `edit_after_purge_answer_asks_again`: B bearbeitet weiter, bevor As Antwort „löschen“ ankommt
    → nach `sync` neue Frage mit `deletion_uid` = As Antwort, nichts gelöscht.
  - `late_copy_of_purged_versions_is_dropped`: C (Zwilling vor der Löschung, ohne Bearbeitung)
    schickt nach dem Grabstein seine alten Versionen an A → A behält nichts davon, keine Frage.
  - `person_purge_vs_edit_asks`.
- [x] **Step 2: Run** `cargo test -p weile-core --test sync_deletion` → FAIL.
- [x] **Step 3: Implement.**
- [x] **Step 4: Run** → PASS, Global-Constraints-Prüfungen grün.
- [x] **Step 5: Commit** „Sync: Grabsteine und Löschabfragen“.

### Task 10: Prüfwerte und Baum (12)

**Files:**
- Create: `crates/weile-core/src/sync/digest.rs`
- Modify: `crates/weile-core/src/sync/mod.rs`, `crates/weile-core/src/lib.rs`
- Test: `crates/weile-core/tests/sync_exchange.rs`

**Interfaces:**
- Produces:
  - Objektschlüssel: `doc:<id>`, `person:<id>`, `del:<uid>`. Dokumente in `sync_held` zählen
    nicht. Objekt = jedes Ziel mit mindestens einer Version oder Zustandszeile, jeder
    Löschdatensatz.
  - Prüfwert = SHA-256 (hex, klein) über `blocks::canonical(&json!({"state": s, "versions": v}))`.
    Dokument: `s` = `{title, anchor_at, anchor_tz, kind, deleted_at, structure (geparst),
    blocks: {<id>: {type, props (geparst), content (geparst oder null)}}}` oder `null` ohne
    Zustandszeile; Person: `{data (geparst), deleted_at}` oder `null`; `v` = sortierte Liste
    `"<uid>:<rev>"` aller Versionen des Ziels. Löschdatensatz: `s` = alle Felder des Datensatzes,
    `v` = `[]`.
  - `#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)] pub struct SyncDigest {
    pub root: String, pub buckets: Vec<String> }` (256 Fächer nach dem ersten Byte von
    SHA-256(Objektschlüssel); Fach = SHA-256 über die nach Schlüssel sortierten Zeilen
    `"<schlüssel>=<prüfwert>\n"`; Wurzel = SHA-256 über die 256 Fachwerte, hintereinander).
  - `Store::sync_digest(&self) -> Result<SyncDigest>`,
    `Store::object_digests(&self, bucket: Option<u8>) -> Result<BTreeMap<String, String>>`,
    `pub fn differing_buckets(a: &SyncDigest, b: &SyncDigest) -> Vec<u8>`.
  - Re-Export `SyncDigest`, `differing_buckets`.

- [x] **Step 1: Write the failing tests:**
  - `synced_stores_have_equal_root`: Bearbeitungen auf beiden, `sync` beidseitig → gleiche
    Wurzel, obwohl sich `version_id`, `updated_at` und Suchindex-Reihenfolge unterscheiden können.
  - `one_block_change_differs_in_one_bucket`: danach ein Block auf A geändert →
    `differing_buckets` hat genau einen Eintrag, `object_digests(Some(b))` unterscheidet sich
    genau bei `doc:<id>`.
  - `held_documents_are_ignored`: leeres neues Dokument auf A → Wurzel von A unverändert.
  - `history_difference_is_detected`: gleicher Stand, aber B fehlt eine ältere Version (per SQL
    samt Eintrag gelöscht) → Wurzeln verschieden.
- [x] **Step 2: Run** → neue Tests FAIL.
- [x] **Step 3: Implement.**
- [x] **Step 4: Run** → PASS, Global-Constraints-Prüfungen grün.
- [x] **Step 5: Commit** „Sync: Prüfwerte und Prüfbaum“.

### Task 11: Eigenschaftstests mit zwei und drei Geräten

**Files:**
- Create: `crates/weile-core/tests/sync_property.rs`

**Interfaces:**
- Consumes: alle öffentlichen Sync-Schnittstellen aus Task 6–10 und `sync_invariant_violations`,
  `deletion_covers`.

**Ablauf je Seed** (SplitMix64; Geräte `dev-0…`, Zwillinge eines Stores mit je eigenem Uhrversatz
von −5 bis +5 Minuten auf `now`; `now` steigt je Schritt um 1 s bis 2 min):
- 60 Schritte, je zufällig: Notiz mit 1–3 Absätzen bzw. Aufgaben (`blocks::TASK_TYPE`) anlegen;
  Text eines Blocks ändern; Aufgabe abhaken/zurücknehmen; Block einfügen (auch als Kind); Block
  löschen; Block verschieben; Titel; Zeitpunkt; Papierkorb/Zurückholen; endgültig löschen (nur aus
  dem Papierkorb); leeres Dokument anlegen und später `discard_if_empty`; Person anlegen/ändern/
  Papierkorb/zurück/endgültig; offenen Konflikt zufällig auflösen; offene Löschabfrage zufällig
  beantworten; Paket von einem zufälligen Gerät an ein anderes mit `limit` 1–50.
- Danach bis Ruhe (höchstens 20 Runden): alle Paare ohne Limit abgleichen, alle Löschabfragen
  zufällig beantworten, `wanted_objects` über `export_objects` aller anderen Geräte bedienen;
  Ruhe = keine Frage, nichts gewünscht, Wurzeln unverändert.
- Nach jedem Schritt die Protokolleinträge des handelnden Geräts merken (`uid` → Gerät, höchstes
  `seq`, Ziel; über `export_changes(&BTreeMap::new(), usize::MAX)`).

- [x] **Step 1: Write the tests:**
  - `two_devices_converge` (150 Seeds) und `three_devices_converge` (60 Seeds); Anzahl per
    Umgebungsvariable `WEILE_SYNC_SEEDS` änderbar. Prüfungen am Ende: (a) gleiche `sync_digest`
    auf allen Geräten, sonst Meldung mit Seed und abweichenden Objektschlüsseln; (b)
    `sync_invariant_violations()` überall leer; (c) gleiche `sync_conflicts()` überall; (d) keine
    verlorene Version: Jede gemerkte `uid` ist auf allen Geräten vorhanden, oder ihr Ziel fehlt
    überall und `deletion_covers(ziel, gerät, seq)` ist auf jedem Gerät wahr.
  - `package_files_roundtrip_in_property_run` (ein Seed, Pakete über `write_to`/`read_from`).
- [x] **Step 2: Run** `cargo test -p weile-core --test sync_property` → Fehler werden in der
  zuständigen Datei mit einem eigenen Regressionstest (`regression_seed_<n>`) behoben, nicht im
  Eigenschaftstest umgangen. Jede Behebung, die eine Regel dieses Plans ändert, steht im Report.
- [x] **Step 3: Run** → PASS; Laufzeit beider Tests im Report (Ziel: unter 60 s im Debug-Build,
  sonst Seeds reduzieren und das im Report begründen).
- [x] **Step 4: Commit** „Sync: Eigenschaftstests Konvergenz und keine verlorene Version“.

### Task 12: Dokumentation

**Files:**
- Modify: `docs/ARCHITECTURE.md` (§6.21 um Etappe 2 erweitern: Köpfe, Zusammenführen, Pakete,
  Löschabfragen, Prüfwerte, Abweichungen; §5 Schema 17), `docs/OPEN_ITEMS.md`, `CHANGELOG.md`
  (Unreleased: Schema 17, endgültiges Löschen hinterlässt Grabsteine, keine sichtbare Änderung),
  `docs/superpowers/specs/2026-12-21-sync-design.md` (Abweichungen 1–4 an den betroffenen
  Stellen einarbeiten: 2 `sync_conflicts` abgeleitet, 4.1/4.3 kein gespeichertes Ergebnis,
  Etappen 2/5 Personen, 3 Zukunftsgrenze; `sync_deletions` statt `purged`/`purge_questions`),
  dieser Plan (Abschnitt „Nachträge aus der Umsetzung“ für Etappe 3 und 4).

- [x] **Step 1: Write** die Änderungen. In die Nachträge gehören mindestens: `agent_created` wird
  nicht übertragen; `document_at`/`restore_version` sehen bei mehreren Köpfen nur den nach
  `valid_from` letzten; `gc_attachments` nach fremdem Löschen fehlt (Etappe 3); Rückmeldung
  „Aus dem Papierkorb geholt“ liegt nur im `ImportReport` (Etappe 4).
- [x] **Step 2: Run** alle Prüfungen aus den Global Constraints → grün.
- [x] **Step 3: Commit** „Sync Etappe 2: Dokumentation“.

## Nachträge aus der Umsetzung (für die Pläne von Etappe 3 und 4)

Etappe 2 ist umgesetzt (Aufgaben 1–12). Entscheidungen und offene Punkte, die spätere Etappen
kennen müssen:

- **Kleinere Lücken:** `agent_created` wird nicht übertragen. `document_at`/`restore_version`
  sehen bei mehreren Köpfen nur den nach `valid_from` letzten. `gc_attachments` nach fremdem
  Löschen fehlt (Etappe 3). `answer_purge_question(keep = false)` ruft `gc_attachments` nicht auf
  (Etappe 3, zusammen mit dem fremden Löschen). Die Rückmeldung „Aus dem Papierkorb geholt“ liegt
  nur im `ImportReport` (Etappe 4).
- **Strukturzusammenführung (R3, R4, R5):** „geändert“ = neu, anderer Elternblock oder nicht in der
  längsten gemeinsamen Teilfolge (LCS) der Geschwisterlisten (Basis gefiltert auf gleichen Eltern im
  Kopf, Kopf gefiltert auf gleichen Eltern in der Basis; bei Gleichstand die lexikografisch kleinste
  Indexfolge der Basis). Blöcke, die Regel 4.2 behält, aber in keinem Strukturkopf stehen, bilden
  zusätzliche Waisen-Seiten (Strukturversion mit höchstem `order_key`, die den Block enthielt); sie
  **fügen nur ein**, verschieben nie einen Block, der schon im Ergebnis steht.
- **R6:** Nach einem gewinnenden „Behalten“ holt ein Gerät, das schon gelöscht hatte, das Objekt
  über `wanted_objects`/`export_objects` neu.
- **R7:** `claim_unassigned` schreibt den Schlüssel `""` in `known` (Grabsteine, Antworten,
  `document_versions`, `person_versions`) auf die neue Gerätekennung um und verschiebt die Werte um
  den Offset der Zuordnung; `""` darf nie in Paketen stehen.
- **R8:** Der Titel einer Löschabfrage kann auf einem Gerät leer sein, das nur ausgeblendete
  Versionen hält. Die Oberfläche braucht einen Platzhalter (Etappe 4).
- **R9/R11 (hingenommener Verlust):** Versionen, die ein Grabstein oder eine Löschantwort deckt,
  können nach einem späteren gewinnenden „Behalten“ überall fehlen, auch bei widersprüchlichen
  Offline-Antworten (Behalten zuerst auf dem löschenden Gerät, Löschen später auf dem
  bearbeitenden). Zugesichert bleibt: Versionen, die keine Löschentscheidung deckt, gehen nie
  verloren. Folge: `wanted_objects` kann für solche Ziele dauerhaft nicht leer bleiben; jeder
  Abgleich machte eine nutzlose Nachholrunde. **Entscheidung für Etappe 3:** Schonfrist vor dem
  Löschen oder unerfüllbare Wünsche merken.
- **Pakete:** `covers` eines eingehenden Pakets wird ohne Konsistenzprüfung gegen die gelieferten
  `seq` übernommen (Etappe 3, Härtung des Transports).
- **Abweichung von den Global Constraints:** Aufgabe 9 hat `src-tauri/src/lib.rs` geändert
  (`purge`, `empty_trash`, `purge_person` bekommen `now()`), obwohl „`src-tauri` bleibt unverändert“
  galt; die geänderten Kernsignaturen verlangten es. Die Änderung ist im Container nicht gebaut
  (GTK fehlt) und muss lokal mit einem Build geprüft werden.
- **Eigenschaftstests:** 150 Seeds mit zwei und 60 mit drei Geräten, rund 58 s seriell im
  Debug-Build, nahe am Ziel von 60 s; `WEILE_SYNC_SEEDS` ändert die Anzahl, `WEILE_SYNC_SEED`
  spielt einen Seed nach.

### Nachträge aus der Abschlussprüfung

- **Konfliktauflösung am Block feldweise (behoben):** `resolve_conflict` übernahm die gewählte
  Blockfassung als Ganzes und machte unstrittige Änderungen anderer Köpfe rückgängig (Häkchen +
  Textkonflikt: Wahl des anderen Texts nahm das Häkchen zurück). Jetzt
  `materialize::resolved_block`: zusammengeführter Stand der lebenden Köpfe, nur die Felder, um
  die die gewählte Fassung streitet, aus ihr; Wahl einer Löschung schreibt eine Löschung.
- **Leere Notizen verwerfen (behoben):** `discard_if_empty`/`discard_empty_documents` verwerfen
  nur noch gehaltene Notizen (`sync_held`). Gehalten heißt nie übertragen, also braucht es keinen
  Grabstein. Eine fremde Notiz, von der erst die Dokumentversion da ist, und eine einmal
  freigegebene eigene Notiz bleiben. Leere Notizen von vor der Migration werden nicht mehr beim
  Start entfernt.
- **Fremde Struktur mit doppelter Block-ID (behoben):** wird abgewiesen (dieselbe Prüfung wie
  beim lokalen Speichern), sonst konnte `Forest::within` endlos laufen.
- **Spec 4.10/4.11 fehlen (Etappe 3, bevor der Abgleich benutzbar wird):** Vereinigung von
  `event_notes`, `mail_imports`, `reminders_sent` und keine doppelten Kalendereinträge. Dazu:
  `remove_state` (Löschschranke *ausblenden* und „keine Dokumentversion“) löscht die Zeile in
  `documents`; das löscht per Kaskade die lokale `event_notes`-Verknüpfung und setzt
  `mail_imports.document_id` auf NULL. Kommt das Dokument wieder, stellt nichts sie her. Mit 4.10
  zusammen lösen.
- **Einspielkosten wachsen mit der Historie (Etappe 3):** `materialize_document` liest jede
  Strukturversion und jede Blockversion eines betroffenen Dokuments. Gemessen: Freigabe einer
  Notiz mit rund 1.700 Blöcken und 1.500 Strukturversionen 200–400 ms, im Debug-Build etwa 10×.
  Nur Köpfe, Basis und Waisen-Kandidaten bei Bedarf lesen; `reindex_linking` nur, wenn sich Titel
  oder `deleted_at` geändert haben.
- **LCS-Tabelle in `tree.rs`:** `(n+1)(m+1)` `usize`, bei 5.000 Geschwistern rund 200 MB. Vorher
  gemeinsamen Anfang und gemeinsames Ende abschneiden (Etappe 3).
- **`Replaced` in `store_foreign`:** gleiche `uid` mit höherem `rev` kann eine Zeile in ein anderes
  Dokument oder einen anderen Block verschieben, ohne das alte Dokument neu zusammenzuführen.
  Prüfen, dass eine Ersetzung ihr Objekt behält (Etappe 3).
- **Regel 4.5:** `edited_unseen` nimmt das Gerät jetzt wie `target_versions` aus dem Protokoll
  (`COALESCE(c.origin_device, v.origin_device)`), passend zu dessen `seq`.
