# Sync Etappe 1 – Fundament: Implementierungsplan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Jede Version in der Historie wird global eindeutig, trägt Gerät, HLC-Zeitstempel,
Revision und Basis, und jede Änderung landet in einem Änderungsprotokoll pro Gerät – ohne
sichtbare Änderung in der App.

**Architecture:** Neues Modul `weile_core::sync` (Uhr, Gerätekennung, Änderungsprotokoll).
Migration 0016 ergänzt die vier Versionstabellen und legt `sync_changes` an, mit Rückfüllung des
Bestands. Die fünf Stellen, die heute Versionen schreiben (`write_block_version`,
`write_structure_version`, `write_document_version`, `people::write_version`, `create_topic`),
stempeln über einen `Stamper` im `Store`. Die App liest die Gerätekennung aus `device.json` im
Konfigurationsordner und übergibt sie beim Öffnen.

**Tech Stack:** Rust, rusqlite 0.43 (bundled SQLite, Fensterfunktionen und `UPDATE … FROM`
verfügbar), uuid (vorhanden), serde_json (vorhanden), Tauri 2.

**Spec:** `docs/superpowers/specs/2026-12-21-sync-design.md` (Abschnitte 1, 2, 3, Etappe 1).
Spätere Etappen bekommen eigene Pläne, die auf den hier erzeugten Schnittstellen aufbauen.

## Global Constraints

- Keine sichtbare Änderung in Oberfläche, MCP-Tools oder Export.
- Keine neuen Crates.
- Schema-Version danach: **16** (`crates/weile-core/migrations/0016_sync_foundation.sql`).
- HLC als `INTEGER`: `(wall_ms << 16) | counter`; Gleichstand bricht `origin_device`.
- `bases` ist JSON `[["<uid>", <rev>], …]`, leer `[]`.
- `kind` im Protokoll: genau `block`, `structure`, `document`, `person`.
- Gerätekennung `""` heißt „noch keinem Gerät zugeordnet“; `Store::with_device` ordnet zu.
- `deviceId` liegt nie in der Datenbank, sondern in `<app_config_dir>/device.json`
  (`{"deviceId": "<uuid v7>"}`).
- Fremde Versionen (`origin_device` ≠ eigenes Gerät) werden nie coalesct; eigene schon, dabei
  `rev + 1`.
- `seq` ist pro Gerät streng steigend; Lücken sind erlaubt (ein Eintrag wird bei neuer Revision
  durch einen mit höherem `seq` ersetzt). Die Spec sagt „lückenlos“; sie wird in Task 8
  entsprechend angepasst.
- Kommentare und Commit-Nachrichten auf Deutsch, wie im Repo. Commits enden mit den
  Co-Authored-By/Claude-Session-Zeilen.

## Review Focus

1. **Große bestehende Bibliothek:** Die Migration 0016 auf zehntausenden Versionen muss in
   Sekunden fertig sein, sonst hängt der Start nach dem Update → Test in Task 3.
2. **Systemuhr springt zurück** (Uhr gestellt, Zeitsync): Neue Versionen müssen trotzdem einen
   höheren HLC bekommen als alle vorhandenen → Tests in Task 1 und Task 4.
3. **Schreibwege ohne Coalescing** (Agent-Schreibzugriffe, `restore_version`, `restore_block`,
   `set_kind`, Papierkorb): Auch sie müssen gestempelt und protokolliert werden → Test in Task 5.
4. **Sicherung wiederherstellen:** Danach müssen Uhr und Zuordnung zur Datenbank passen (HLC über
   allen wiederhergestellten Versionen) → Test in Task 4.
5. **Datenbank auf ein anderes Gerät kopiert:** Vorhandene Versionen behalten ihr Gerät, neue
   bekommen das neue; kein `seq`-Zusammenstoß → Test in Task 4.

---

### Task 1: Hybride logische Uhr

**Files:**
- Create: `crates/weile-core/src/sync/mod.rs`, `crates/weile-core/src/sync/clock.rs`
- Modify: `crates/weile-core/src/lib.rs` (`pub mod sync;`)

**Interfaces:**
- Produces: `sync::clock::Clock` mit `Clock::new(last: i64) -> Clock`,
  `fn tick(&mut self, now_ms: i64) -> i64`, `fn observe(&mut self, remote: i64)`,
  `fn last(&self) -> i64`; freie Funktion `sync::clock::wall_ms(hlc: i64) -> i64` (`hlc >> 16`).

- [ ] **Step 1: Write the failing tests** in `clock.rs` (`#[cfg(test)] mod tests`):
  - `tick_uses_wall_time`: `Clock::new(0).tick(1_000)` == `1_000 << 16`.
  - `tick_is_strictly_increasing_within_same_ms`: zwei `tick(1_000)` → zweiter == erster + 1.
  - `tick_survives_clock_going_backwards`: `tick(5_000)`, dann `tick(1_000)` → größer als der erste.
  - `observe_moves_clock_forward`: `observe(9_000 << 16)`, dann `tick(1_000)` > `9_000 << 16`.
  - `wall_ms_roundtrip`: `wall_ms(tick(1_234))` == 1_234.
- [ ] **Step 2: Run** `cargo test -p weile-core sync::clock` → FAIL (Modul fehlt).
- [ ] **Step 3: Implement** `Clock`: `tick` = `max(now_ms << 16, last + 1)`, merkt sich das
  Ergebnis; `observe` = `last = max(last, remote)`.
- [ ] **Step 4: Run** `cargo test -p weile-core sync::clock` → PASS.
- [ ] **Step 5: Commit** „Sync: hybride logische Uhr“.

### Task 2: Gerätekennung außerhalb der Datenbank

**Files:**
- Create: `crates/weile-core/src/sync/device.rs`

**Interfaces:**
- Produces: `sync::device::DEVICE_FILE: &str = "device.json"`,
  `sync::device::load_or_create(config_dir: &Path) -> Result<String>`.

- [ ] **Step 1: Write the failing tests:**
  - `creates_and_reuses_device_id`: leerer Temp-Ordner → Kennung ist UUID (36 Zeichen),
    `device.json` existiert; zweiter Aufruf liefert dieselbe.
  - `creates_missing_config_dir`: Ordner existiert nicht → wird angelegt, Kennung geliefert.
  - `broken_file_is_replaced`: `device.json` mit Müll → neue Kennung, Datei danach gültig
    (eine Kennung zu verlieren ist harmlos, solange Sync noch nicht eingeschaltet ist; ab Etappe 3
    wird das neu bewertet).
- [ ] **Step 2: Run** `cargo test -p weile-core sync::device` → FAIL.
- [ ] **Step 3: Implement** wie `library::save_location`: schreiben über `device.json.tmp` und
  `rename`; Inhalt `{"deviceId": "<Uuid::now_v7()>"}`.
- [ ] **Step 4: Run** → PASS.
- [ ] **Step 5: Commit** „Sync: Gerätekennung in device.json“.

### Task 3: Migration 0016 mit Rückfüllung

**Files:**
- Create: `crates/weile-core/migrations/0016_sync_foundation.sql`
- Modify: `crates/weile-core/src/db.rs` (Migration eintragen; `#[doc(hidden)] pub fn
  migrate_to(conn: &mut Connection, version: i64) -> Result<()>` für Tests, `migrate` nutzt sie)
- Test: `crates/weile-core/tests/sync_migration.rs`

**Interfaces:**
- Produces (Schema): in `block_versions`, `structure_versions`, `document_versions`,
  `person_versions` je `uid TEXT`, `origin_device TEXT NOT NULL DEFAULT ''`,
  `hlc INTEGER NOT NULL DEFAULT 0`, `rev INTEGER NOT NULL DEFAULT 1`,
  `bases TEXT NOT NULL DEFAULT '[]'`; je `CREATE UNIQUE INDEX … (uid)`. Tabelle:

```sql
CREATE TABLE sync_changes (
  origin_device TEXT NOT NULL,
  seq           INTEGER NOT NULL,
  kind          TEXT NOT NULL CHECK (kind IN ('block','structure','document','person')),
  uid           TEXT NOT NULL UNIQUE,
  rev           INTEGER NOT NULL,
  hlc           INTEGER NOT NULL,
  PRIMARY KEY (origin_device, seq)
);
```

- [ ] **Step 1: Write the failing tests** (Datei-DB im Temp-Ordner, mit `migrate_to(15)` anlegen,
  Bestand per SQL einfügen: Dokument mit 3 Versionen desselben Blocks, 2 Strukturversionen,
  2 Dokumentversionen, eine Person mit 2 Versionen; dann `db::migrate`):
  - `backfill_gives_every_version_a_unique_uid`: keine `uid` NULL, Anzahl verschiedener = Anzahl
    Zeilen, über alle vier Tabellen.
  - `backfill_hlc_from_last_edit`: `hlc == last_edit << 16` für jede Zeile; `origin_device == ''`;
    `rev == 1`.
  - `backfill_bases_chain_per_object`: erste Version eines Objekts `bases = '[]'`, jede weitere
    `[["<uid der vorigen>",1]]` (vorige = nächstkleinere `version_id` desselben Blocks bzw.
    Dokuments bzw. derselben Person).
  - `backfill_logs_every_version`: `sync_changes` hat so viele Zeilen wie alle Versionen zusammen,
    `seq` 1…n in `hlc`-Reihenfolge, `origin_device == ''`, `kind` passend.
  - `migration_is_fast_on_large_library`: 20 000 Blockversionen (500 Dokumente × 40) → `migrate`
    unter 10 s (Debug-Build).
- [ ] **Step 2: Run** `cargo test -p weile-core --test sync_migration` → FAIL.
- [ ] **Step 3: Write the migration.** Spalten mit `ALTER TABLE`; `uid` per
  `lower(hex(randomblob(16)))` (Bestands-UIDs sind keine UUIDs, nur eindeutig; das ist so gewollt);
  `hlc` per `last_edit << 16` (alle vier Tabellen haben `last_edit`); `bases` per `UPDATE … FROM (SELECT version_id, LAG(uid) OVER (PARTITION BY
  <Objekt> ORDER BY version_id) AS prev …)`; `sync_changes` per `INSERT … SELECT` über die
  Vereinigung der vier Tabellen mit `ROW_NUMBER() OVER (ORDER BY hlc, kind, uid)`. Indizes
  erst nach der Rückfüllung anlegen.
- [ ] **Step 4: Run** → PASS; außerdem `cargo test -p weile-core` → alle bisherigen Tests grün
  (insbesondere `db::tests::migrates_once_and_is_idempotent`).
- [ ] **Step 5: Commit** „Sync: Migration 0016, Versionen global eindeutig, Änderungsprotokoll“.

### Task 4: Gerät und Uhr im Store

**Files:**
- Create: `crates/weile-core/src/sync/stamp.rs`
- Modify: `crates/weile-core/src/store.rs` (Feld `pub(crate) stamper: Stamper`, Konstruktoren,
  `refresh_after_restore`), `crates/weile-core/src/sync/mod.rs`
- Test: `crates/weile-core/src/sync/stamp.rs` (`#[cfg(test)]`, liest `sync_changes` direkt über
  `store.conn`)

**Interfaces:**
- Consumes: `Clock` (Task 1).
- Produces:
  - `pub(crate) struct Stamper { device: String, clock: Clock }` mit
    `fn device(&self) -> &str`, `fn next(&mut self, now_ms: i64) -> i64` (= `clock.tick`).
  - `pub(crate) fn Stamper::load(conn: &Connection, device: &str) -> Result<Stamper>`: Uhr startet
    bei `max(hlc)` aus `sync_changes` (0 bei leer).
  - `Store::with_device(self, device_id: &str) -> Result<Store>`: ordnet alle Zeilen mit
    `origin_device = ''` (vier Versionstabellen und `sync_changes`) diesem Gerät zu; `seq` der
    zugeordneten Protokolleinträge wird um das bisherige `max(seq)` des Geräts verschoben;
    danach `Stamper::load`.
  - `Store::device_id(&self) -> &str`.
  - Ohne `with_device` ist das Gerät `""` (Tests, MCP-Beispiel).

- [ ] **Step 1: Write the failing tests:**
  - `new_store_has_unassigned_device`: `Store::open_in_memory()` → `device_id() == ""`.
  - `with_device_claims_unassigned_versions`: Bestand aus der Migration (Zeilen mit
    `origin_device = ''` per SQL eingefügt) → nach `with_device("dev-a")` haben alle Zeilen der
    vier Versionstabellen und von `sync_changes` das Gerät `dev-a`, `seq` weiterhin eindeutig.
  - `copied_library_keeps_origin_of_old_versions`: Datei-DB mit `with_device("dev-a")` bearbeiten,
    schließen, mit `with_device("dev-b")` öffnen, weiter bearbeiten → alte Einträge `dev-a`, neue
    `dev-b`, je Gerät `seq` ohne Zusammenstoß.
  - `clock_starts_above_stored_versions`: Datei-DB, Version mit `now = T0 + 1 Tag` speichern,
    schließen, neu öffnen, mit `now = T0` speichern → neuer `hlc` > alter `hlc`.
  - `restore_backup_reloads_clock`: Sicherung anlegen, danach mit späterem `now` speichern,
    Sicherung zurückspielen, wieder speichern → `hlc` größer als jede Version in der
    wiederhergestellten DB, Gerät unverändert.
- [ ] **Step 2: Run** `cargo test -p weile-core sync::stamp` → FAIL.
- [ ] **Step 3: Implement** `Stamper` und `Store::with_device`; `from_connection` und
  `open_in_memory` laden einen `Stamper` mit Gerät `""`; `refresh_after_restore` lädt den
  Stamper neu (Gerät bleibt) und ordnet `''`-Zeilen dem Gerät zu, falls eines gesetzt ist.
- [ ] **Step 4: Run** → PASS, `cargo test -p weile-core` grün.
- [ ] **Step 5: Commit** „Sync: Gerät und Uhr im Store“.

### Task 5: Versionen stempeln und protokollieren

**Files:**
- Create: `crates/weile-core/src/sync/log.rs`
- Modify: `crates/weile-core/src/store.rs` (`write_block_version`, `write_structure_version`,
  `write_document_version`, `create_topic`), `crates/weile-core/src/people.rs` (`write_version`)
- Test: `crates/weile-core/src/sync/log.rs` (`#[cfg(test)]`, braucht Zugriff auf `conn`)

**Interfaces:**
- Consumes: `Stamper` (Task 4).
- Produces:
  - `pub(crate) enum ChangeKind { Block, Structure, Document, Person }` mit
    `fn as_str(self) -> &'static str` und `fn table(self) -> &'static str`.
  - `pub(crate) fn log_change(tx: &Transaction, device: &str, kind: ChangeKind, uid: &str,
    rev: i64, hlc: i64) -> Result<()>`: löscht einen vorhandenen Eintrag mit dieser `uid` und
    fügt einen neuen mit `seq = max(seq des Geräts) + 1` ein.
  - Jede `write_*`-Funktion bekommt `stamper: &mut Stamper` als zusätzlichen Parameter.
    Neue Version: `uid = Uuid::now_v7()`, `origin_device = stamper.device()`,
    `hlc = stamper.next(now)`, `rev = 1`, `bases = [[uid, rev]]` der bisher letzten Version des
    Objekts (oder `[]`), dann `log_change`. Coalescing nur, wenn zusätzlich zur bisherigen
    Bedingung `origin_device` der letzten Version == `stamper.device()`; dann `rev + 1`, neuer
    `hlc`, `log_change`. Die Massen-Aktualisierung in `create_topic` setzt für jede betroffene
    Zeile ebenfalls `rev + 1`, neuen `hlc` und protokolliert.

- [ ] **Step 1: Write the failing tests:**
  - `new_version_is_stamped_and_logged`: Dokument anlegen, speichern → jede neue Zeile in den
    Versionstabellen hat `uid` (36 Zeichen), Gerät, `hlc > 0`, `rev = 1`; zu jeder `uid` genau ein
    Eintrag in `sync_changes` mit gleichem `rev`/`hlc`/`kind`.
  - `coalescing_bumps_revision_and_moves_change`: zweimal innerhalb von 30 s speichern → dieselbe
    `uid`, `rev = 2`, höherer `hlc`; in `sync_changes` nur ein Eintrag für die `uid`, mit höherem
    `seq` als vorher.
  - `foreign_version_is_never_coalesced`: speichern, letzte Blockversion per SQL auf
    `origin_device = 'dev-x'` setzen, innerhalb von 30 s erneut speichern → neue Zeile mit neuer
    `uid`, `bases = [["<uid der fremden>",1]]`; die fremde Zeile unverändert.
  - `bases_name_previous_revision`: speichern, nach 31 s erneut → zweite Version
    `bases = [["<erste uid>", <rev der ersten>]]`.
  - `all_write_paths_are_logged`: je einmal `as_agent` + `save_document`, `restore_version`,
    `restore_block`, `set_title`, `set_anchor`, `set_kind`, `trash`, `restore`, `create_topic`,
    `create_person`, `update_person`, `trash_person`, `restore_person` → Anzahl Zeilen in allen vier
    Versionstabellen == Anzahl Zeilen in `sync_changes`, und jede `uid` kommt in beiden vor.
- [ ] **Step 2: Run** `cargo test -p weile-core sync::log` → FAIL.
- [ ] **Step 3: Implement** `log_change` und die Änderungen an den fünf Schreibstellen.
- [ ] **Step 4: Run** → PASS; `cargo test --workspace` grün (MCP-Tests schreiben auch).
- [ ] **Step 5: Commit** „Sync: Versionen stempeln, fremde nie zusammenfassen, protokollieren“.

### Task 6: Endgültiges Löschen räumt das Protokoll mit auf

**Files:**
- Modify: `crates/weile-core/src/store.rs` (`purge_rows`), `crates/weile-core/src/people.rs`
  (`purge_person`)
- Test: `crates/weile-core/src/sync/log.rs`

**Interfaces:**
- Consumes: Tabelle `sync_changes` (Task 3).
- Produces: nach `purge`/`empty_trash` bzw. dem endgültigen Löschen einer Person keine
  Einträge in `sync_changes` mehr, deren `uid` auf eine gelöschte Version zeigt. (Grabsteine
  kommen in Etappe 2.)

- [ ] **Step 1: Write the failing tests:**
  - `purge_removes_log_entries`: Dokument mit Versionen, `trash`, `purge` → kein Eintrag in
    `sync_changes` ohne passende Zeile in einer Versionstabelle.
  - `purging_person_removes_log_entries`: dasselbe für eine Person.
- [ ] **Step 2: Run** → FAIL.
- [ ] **Step 3: Implement:** vor dem Löschen der Versionen `DELETE FROM sync_changes WHERE uid IN
  (SELECT uid FROM <tabelle> WHERE <objekt> = ?1)` für jede betroffene Versionstabelle.
- [ ] **Step 4: Run** → PASS.
- [ ] **Step 5: Commit** „Sync: endgültiges Löschen entfernt Protokolleinträge“.

### Task 7: Lese-Schnittstelle für das Protokoll

**Files:**
- Modify: `crates/weile-core/src/sync/log.rs`, `crates/weile-core/src/sync/mod.rs`,
  `crates/weile-core/src/lib.rs` (Re-Export `pub use sync::{ChangeEntry, ChangeKind};`
  → `ChangeKind` wird dafür `pub`)
- Test: `crates/weile-core/tests/sync_store.rs`

**Interfaces:**
- Produces:
  - `pub struct ChangeEntry { pub origin_device: String, pub seq: i64, pub kind: ChangeKind,
    pub uid: String, pub rev: i64, pub hlc: i64 }` (`Debug, Clone, PartialEq`).
  - `Store::changes_since(&self, origin_device: &str, after_seq: i64, limit: usize) ->
    Result<Vec<ChangeEntry>>`, aufsteigend nach `seq`.
  - `Store::version_vector(&self) -> Result<std::collections::BTreeMap<String, i64>>`:
    höchstes `seq` je Gerät.

- [ ] **Step 1: Write the failing tests:**
  - `changes_since_pages_in_order`: 5 Änderungen auf `dev-a` → `changes_since("dev-a", 0, 2)`
    liefert 2 mit steigendem `seq`, Folgeaufruf mit dem letzten `seq` die nächsten.
  - `version_vector_reports_highest_seq_per_device`: Bibliothek mit `dev-a`-Einträgen, kopiert
    und mit `dev-b` weiterbearbeitet → Vektor hat beide Geräte mit ihrem höchsten `seq`.
  - `coalesced_change_reappears_after_cursor`: `changes_since` merken, im Fenster erneut speichern
    → die `uid` erscheint wieder nach dem gemerkten `seq`, mit `rev = 2`.
- [ ] **Step 2: Run** `cargo test -p weile-core --test sync_store` → FAIL.
- [ ] **Step 3: Implement** (einfache `SELECT … ORDER BY seq LIMIT`; der Index des
  Primärschlüssels reicht).
- [ ] **Step 4: Run** → PASS.
- [ ] **Step 5: Commit** „Sync: Protokoll lesbar nach Gerät und Stand“.

### Task 8: App bindet die Gerätekennung ein, Doku

**Files:**
- Modify: `src-tauri/src/library.rs` (in `open_at`: `device::load_or_create(&config_dir)`
  und `.with_device(&id)` auf den geöffneten Store; ein Fehler beim Lesen/Schreiben von
  `device.json` wird als Warnung gemeldet, der Store bleibt dann ohne Gerät), Feld
  `device_id: Option<String>` im `State`, einmal beim Start geladen
- Modify: `docs/ARCHITECTURE.md` (neuer Abschnitt „6.21 Sync zwischen Geräten (Etappe 1:
  Fundament)“ mit Schema, Regeln und Verweis auf Spec und Plan; Abschnitt 1: Nicht-Ziel „Sync“
  durch Verweis auf 6.21 ersetzen; Schema in Abschnitt 5 um die neuen Spalten und `sync_changes`
  ergänzen), `docs/OPEN_ITEMS.md` (Stand: Fundament mit Tests, kein Sync nutzbar),
  `CHANGELOG.md` (unter „Unreleased“: „Vorbereitung für Sync: Versionen sind geräteübergreifend
  eindeutig; keine sichtbare Änderung“), `docs/superpowers/specs/2026-12-21-sync-design.md`
  (Abschnitt 1: `seq` „streng steigend, Lücken erlaubt“ statt „lückenlos“; Abschnitt 2: Bestands-
  `uid` sind zufällige Hex-Kennungen; Gerät `""` = nicht zugeordnet)
- Test: `src-tauri/src/library.rs` (`#[cfg(test)]`)

**Interfaces:**
- Consumes: `sync::device::load_or_create` (Task 2), `Store::with_device` (Task 4).

- [ ] **Step 1: Write the failing test** `open_assigns_device_from_config_dir`: Temp-Ordner als
  Konfigurations- und Bibliotheksordner. `open_at` braucht einen `AppHandle`; dafür die
  Kennungslogik in eine reine Funktion `fn open_store(db_dir: &Path, config_dir: &Path, now: i64)
  -> Result<(Store, Vec<String>), String>` auslagern, die `open_at` aufruft, und diese testen →
  `store.device_id()` == Inhalt von `device.json`; zweimal öffnen → gleiche Kennung.
- [ ] **Step 2: Run** `cargo test -p weile-app open_assigns_device` → FAIL.
- [ ] **Step 3: Implement** die Einbindung; Doku-Änderungen wie oben.
- [ ] **Step 4: Run** `cargo test --workspace` und `npm test` → grün; `cargo clippy --workspace
  --all-targets -- -D warnings` sauber.
- [ ] **Step 5: Commit** „Sync Etappe 1: Gerätekennung in der App, Dokumentation“.

---

## Nachträge aus der Umsetzung (für die Pläne von Etappe 2 und 3)

Etappe 1 ist umgesetzt (bis Commit `3ec399a`). Entscheidungen und offene Punkte, die spätere
Etappen kennen müssen:

- **`sync_seq`** (Merkwert pro Gerät) ist die Quelle für „höchstes `seq`“: `log_change`,
  `version_vector` und `claim_unassigned` nehmen jeweils das Maximum aus `sync_seq` und
  `sync_changes`. Endgültiges Löschen senkt ihn nie. Ausnahme: Eine zurückgespielte Sicherung
  bringt ihren älteren Stand mit (laut Spec §9 verlässt das Gerät dann den Verbund).
- **Bestands-`seq`** sind nach `(hlc, kind, version_id)` vergeben; Bestandsversionen können
  denselben HLC haben. Zusammenführen muss kausal über `bases` ordnen, nicht nur über HLC/`seq`.
- **Etappe 2:** `Clock::observe` muss unplausible fremde HLC-Werte (nahe `i64::MAX`) abweisen;
  `Stamper::load` muss auch HLCs von Grabsteinen und empfangenen Versionen berücksichtigen;
  fremde Protokolleinträge brauchen einen eigenen Einfügeweg, der `(origin_device, seq)` des
  Absenders behält (`log_change` vergibt immer die lokale nächste Nummer); ein Prüfhelfer für die
  Eigenschaftstests: ein Protokolleintrag je Version mit gleichem `rev`/`hlc`/`kind`, und
  `sync_seq ≥ MAX(seq)` je Gerät.
- **Etappe 3:** `device::read_id` erzeugt bei jedem Lesefehler eine neue Kennung; sobald Sync an
  ist, darf das nur bei fehlender oder unlesbarer Datei passieren, und die Kennung sollte
  normalisiert werden. Die Einbindung in `src-tauri/src/library.rs` (`open_at` →
  `open_library_store`) wurde im Container nicht kompiliert und muss lokal gebaut werden.
- **Später, klein:** `prepare_cached` für die Schreibpfade der Versionen (Tippen).
