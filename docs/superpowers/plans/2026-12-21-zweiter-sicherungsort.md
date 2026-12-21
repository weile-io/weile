# Zweiter Sicherungsort – Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Jede geprüfte Datenbank-Sicherung samt Anhängen landet zusätzlich geprüft in einem zweiten Ordner (typisch ein Cloud-Ordner), wird dort nach derselben Regel aufgeräumt, ein Ausbleiben fällt nach 3 Tagen auf, und aus einer solchen Sicherung lässt sich auf einem neuen Rechner eine Bibliothek anlegen.

**Architecture:** Die Logik liegt in `weile-core` (neues Modul `second.rs`, kleine Erweiterungen in `backup.rs`, `library.rs`, `store.rs`), getestet ohne Tauri. `src-tauri` speichert den Ordner, stößt den Abgleich nach jeder Sicherung und stündlich im Hintergrund an und bietet die Befehle; das Frontend erweitert `BackupSettings.tsx` und `LibraryView.tsx`.

**Tech Stack:** Rust (rusqlite, uuid – beides schon da), Tauri 2, React + TypeScript, vitest.

**Spec:** `docs/superpowers/specs/2026-12-21-zweiter-sicherungsort-design.md`

## Global Constraints

- Einstellungen: `libraryId` (JSON-String, UUID v4), `secondBackupDir` (JSON-String, leer = aus). Beide nur vom Backend schreibbar (`is_protected` in `src-tauri/src/lib.rs`, wie `backup::DIR_SETTING`).
- Veraltet: neueste Kopie dieser Bibliothek im zweiten Ordner älter als `STALE_MS = 3 * 86_400_000` ms.
- Aufbewahrung im zweiten Ordner: exakt `backup::keep_set` (7/4/12, Sonderfälle 30 Tage), angewandt nur auf Sicherungen mit eigener `libraryId`.
- In den zweiten Ordner wird nur kopiert, was die eigene `libraryId` trägt; Dateien mit fremder oder fehlender Kennung werden weder kopiert noch gelöscht.
- Kopieren immer über `<name>.tmp` + `rename`; Kopie mit `backup::verify` prüfen, bei Fehler Kopie löschen und Fehler melden.
- Alle Texte zweisprachig: `tr!("Deutsch", "English")` in Rust, `t('Deutsch')` mit Eintrag im i18n-Katalog im Frontend.
- Kein Store-Lock während des Kopierens; der Abgleich braucht nur `library_id` und die beiden Pfade.

## Review Focus

1. **Zweiter Ordner gerade nicht da** (Cloud-Laufwerk nicht eingehängt, Ordner gelöscht): kein Absturz, kein Anlegen eines leeren Ordnerbaums an falscher Stelle, Fehler im Status, beim nächsten Lauf nachgeholt — Test in Task 3 (`unreachable_dir_reports_error`; der Ordner wird **nicht** neu angelegt, wenn er fehlt).
2. **Zwei Bibliotheken im selben Ordner:** Aufräumen lässt fremde Sicherungen stehen — Test in Task 3 (`prune_leaves_foreign_library_alone`).
3. **Halb hochgeladene/kaputte Kopie im zweiten Ordner** (Sync-Dienst hat eine Datei mit gleichem Namen, aber falschem Inhalt): Datei mit gleichem Namen wird nicht als „vorhanden“ gezählt, wenn die Größe abweicht → neu kopieren — Test in Task 3 (`size_mismatch_is_copied_again`).
4. **Wiederherstellen ohne `attachments/` neben der Sicherung** (Nutzer hat nur die `.db` kopiert): Bibliothek wird angelegt, Hinweis „Anhänge fehlen“ — Test in Task 4 (`restore_without_attachments_warns`).
5. **Wiederherstellen in einen nicht leeren Ordner oder aus einer neueren Version:** abgelehnt, nichts geschrieben — Test in Task 4.

---

### Task 1: Kennung der Bibliothek

**Files:**
- Modify: `crates/weile-core/src/store.rs` (Einstellungen-Abschnitt), `crates/weile-core/src/backup.rs` (`open_with_backups`)
- Test: `crates/weile-core/tests/backup.rs`

**Interfaces:**
- Produces:
  - `pub const LIBRARY_ID_SETTING: &str = "libraryId";` (in `store.rs`, re-exportiert wie die anderen Konstanten)
  - `impl Store { pub fn library_id(&self) -> Result<Option<String>>; pub fn ensure_library_id(&mut self) -> Result<String> }` — legt `uuid::Uuid::new_v4()` an, wenn sie fehlt.
  - `pub fn backup::library_id_of(path: &Path) -> Option<String>` — öffnet nur lesend (`SQLITE_OPEN_READ_ONLY`), liest `settings.libraryId`; `None` bei Fehler oder fehlendem Eintrag.
- `open_with_backups` ruft `ensure_library_id` **nach** der Migration und **vor** `daily_backup`.

- [ ] **Step 1: Tests:** `library_id_is_created_once` (zweimal `ensure_library_id` → gleicher Wert, 36 Zeichen); `backup_carries_library_id` (`backup_now` → `library_id_of(datei) == Some(id)`); `library_id_of_old_backup_is_none` (Sicherung vor `ensure_library_id` → `None`); `open_with_backups_sets_id` (frische Datenbank → danach `library_id()` ist `Some`).
- [ ] **Step 2:** `cargo test -p weile-core --test backup library_id` → FAIL.
- [ ] **Step 3:** Implementieren.
- [ ] **Step 4:** `cargo test -p weile-core` → PASS.
- [ ] **Step 5:** Commit `Bibliothek bekommt eine feste Kennung (libraryId)`.

### Task 2: Aufräumen mit Filter

**Files:**
- Modify: `crates/weile-core/src/backup.rs`
- Test: Unit-Tests im `mod tests` von `backup.rs`

**Interfaces:**
- Produces: `pub fn prune_matching(dir: &Path, now: i64, ours: impl Fn(&BackupInfo) -> bool) -> Result<Vec<String>>` — wendet `keep_set` nur auf `list(dir)` gefiltert mit `ours` an, löscht nur aus dieser Teilmenge. `prune(dir, now)` wird zu `prune_matching(dir, now, |_| true)`.

- [ ] **Step 1: Test** `prune_matching_ignores_others`: 10 tägliche Sicherungen „unsere“ + 10 „fremde“ (Filter über Dateinamen-Menge) → nur von „unseren“ werden die über 7/4/12 hinaus gelöscht, alle fremden bleiben.
- [ ] **Step 2:** → FAIL. **Step 3:** implementieren. **Step 4:** `cargo test -p weile-core backup` → PASS (bestehende `prune`-Tests unverändert grün).
- [ ] **Step 5:** Commit.

### Task 3: Abgleich mit dem zweiten Ordner

**Files:**
- Create: `crates/weile-core/src/second.rs` (in `lib.rs` als `pub mod second;`)
- Test: `crates/weile-core/tests/second.rs`

**Interfaces:**
- Consumes: `backup::{list, verify, library_id_of, prune_matching, BackupInfo}`, `library::sync_service`.
- Produces:
  - `pub const DIR_SETTING: &str = "secondBackupDir"; pub const STALE_MS: i64 = 3 * 86_400_000;`
  - `impl Store { pub fn second_backup_dir(&self) -> Option<PathBuf> }` (leer/fehlend → `None`)
  - `pub struct SyncReport { pub copied: Vec<String>, pub removed: Vec<String>, pub attachments_copied: usize }`
  - `pub fn sync(library_id: &str, local_dir: &Path, second_dir: &Path, now: i64) -> Result<SyncReport>` — Ablauf: (1) `second_dir` muss existieren, sonst `Error::Invalid(tr!("Zweiter Sicherungsort nicht erreichbar: {}", "Second backup location not reachable: {}"))`, **nicht** anlegen; (2) Anhänge von `local_dir/attachments` nach `second_dir/attachments` ergänzen (gleiche Logik wie `mirror_attachments`, dafür eine gemeinsame freie Funktion `backup::mirror_dir(src: &Path, dst: &Path) -> Result<usize>` herausziehen); (3) jede lokale Sicherung mit `library_id_of == Some(library_id)`, die im zweiten Ordner fehlt oder deren Größe abweicht, kopieren und prüfen; (4) `prune_matching(second_dir, now, |b| library_id_of(&second_dir.join(&b.file_name)).as_deref() == Some(library_id))`.
  - `#[derive(Serialize, ts)] #[serde(rename_all="camelCase")] pub struct SecondStatus { pub dir: String, pub service: Option<String>, pub newest_at: Option<i64>, pub stale: bool, pub error: Option<String> }`
  - `pub fn status(library_id: &str, second_dir: &Path, now: i64) -> SecondStatus` — `newest_at` = neueste eigene Sicherung im zweiten Ordner; `stale = newest_at.map_or(true, |t| now - t > STALE_MS)`; `error` gesetzt, wenn der Ordner nicht existiert.

- [ ] **Step 1: Tests** (Temp-Ordner, echte Sicherungen über `Store::backup_now`):
  - `copies_and_verifies_own_backups` → gleiche Dateinamen, `verify` ok, Anhang unter `attachments/<ab>/…`.
  - `second_run_copies_nothing` → `copied` leer.
  - `size_mismatch_is_copied_again` (Datei im zweiten Ordner abschneiden → wird neu kopiert und ist danach gültig).
  - `foreign_backups_are_not_copied` (Sicherung ohne/anderer Kennung im lokalen Ordner → nicht kopiert).
  - `prune_leaves_foreign_library_alone` (zweiter Store mit anderer Kennung legt 10 Sicherungen in denselben zweiten Ordner; nach `sync` des ersten bleiben alle 10 fremden).
  - `unreachable_dir_reports_error` (Pfad existiert nicht → `Err`, Pfad existiert danach weiterhin nicht).
  - `status_stale_after_three_days` (neueste Kopie `now - STALE_MS - 1` → `stale`; `now - STALE_MS + 1` → nicht).
  - `status_detects_service` (Pfad mit Komponente `Dropbox` → `service == Some("Dropbox")`).
- [ ] **Step 2:** `cargo test -p weile-core --test second` → FAIL.
- [ ] **Step 3:** Implementieren.
- [ ] **Step 4:** `cargo test -p weile-core` → PASS.
- [ ] **Step 5:** Commit `Zweiter Sicherungsort: Abgleich, Prüfung, Aufräumen nur eigener Sicherungen`.

### Task 4: Bibliothek aus Sicherung anlegen

**Files:**
- Modify: `crates/weile-core/src/library.rs`
- Test: `crates/weile-core/tests/library.rs`

**Interfaces:**
- Produces: `pub fn create_from_backup(backup_file: &Path, target_dir: &Path) -> Result<CreateReport>` mit `pub struct CreateReport { pub attachments_copied: usize, pub attachments_missing: bool }`. Regeln: `target_dir` muss leer sein (`is_empty_dir`, gleiche Meldung wie `copy_library`); `backup::verify` muss ok sein und die Version ≤ `SCHEMA_VERSION` (Meldung wie `verify_library`); Datei nach `target/weile.db.tmp` kopieren, dann umbenennen; `attachments/` aus `backup_file.parent()` mit `copy_tree` übernehmen, falls vorhanden, sonst `attachments_missing = true`. Bei Fehler: `remove_library_files(target_dir)`.

- [ ] **Step 1: Tests:** `restore_creates_openable_library` (danach `verify_library(target)` ok, Dokument vorhanden über `Store::open`, Anhang-Datei vorhanden); `restore_keeps_library_id`; `restore_without_attachments_warns`; `restore_into_non_empty_dir_fails` (Ordner danach unverändert); `restore_from_newer_version_fails` (Sicherung mit `PRAGMA user_version` bzw. dem Schema-Marker auf `SCHEMA_VERSION + 1` setzen → Err, Ziel leer).
- [ ] **Step 2:** → FAIL. **Step 3:** implementieren. **Step 4:** `cargo test -p weile-core --test library` → PASS.
- [ ] **Step 5:** Commit.

### Task 5: Desktop-App – Einstellung, Hintergrund-Abgleich, Befehle

**Files:**
- Create: `src-tauri/src/second_backup.rs`
- Modify: `src-tauri/src/lib.rs` (Modul; `is_protected` um `second::DIR_SETTING` und `LIBRARY_ID_SETTING`; neue Befehle registrieren; `backup_now`, `choose_backup_dir` danach `second_backup::kick`), `src-tauri/src/backups.rs` (`Status` um `second: Option<SecondStatus>`; stündliche Schleife ruft nach `daily_backup` `second_backup::kick`), `src-tauri/src/library.rs` (`create_from_backup`-Ablauf), `src-tauri/src/bindings.rs` (`SecondStatus`), `src/api/generated.ts` (neu erzeugen: `WEILE_UPDATE_BINDINGS=1 cargo test -p weile-app bindings`).

**Interfaces:**
- `pub fn kick<R: Runtime>(app: &AppHandle<R>)` — `AtomicBool`-Sperre gegen parallele Läufe; im Thread: unter Lock `library_id`, lokaler Ordner, zweiter Ordner lesen; Lock frei; `second::sync`; Fehler → `backups::add_warning(app, tr!("Kopie an den zweiten Sicherungsort fehlgeschlagen: {e}", "Copy to the second backup location failed: {e}"))`; danach Event `backup-warning` (vorhandenes Event, damit die Ansicht neu lädt). Nach dem Lauf: ist `status(..).stale`, einmal je App-Start bzw. je Tag zusätzlich eine Warnung „Seit mehr als 3 Tagen keine Kopie am zweiten Sicherungsort.“ / "No copy at the second backup location for more than 3 days."
- Befehle: `choose_second_backup_dir() -> Option<backups::Status>` (Ordnerdialog „Zweiten Sicherungsort wählen“; nicht derselbe Ordner wie der lokale Backup-Ordner und nicht innerhalb der Bibliothek → Fehler; speichert; `backup_now(Reason::Manual)`, damit eine Sicherung mit Kennung existiert; `kick`); `reset_second_backup_dir() -> backups::Status`; `create_library_from_backup() -> Option<library::OpenResult>` (Dateidialog für `*.db`, dann Ordnerdialog für den leeren Zielordner, `library::create_from_backup`, dann wie `open_other` umschalten; `attachments_missing` → Warnung „Neben der Sicherung lag kein Ordner attachments/. Anhänge fehlen.“).

- [ ] **Step 1: Test** (reine Funktion, ohne Tauri): `fn validate_second_dir(second: &Path, local_backups: &Path, library: &Path) -> Result<(), String>` — gleich wie lokal → Err; innerhalb der Bibliothek → Err; anderer Ordner → Ok.
- [ ] **Step 2:** → FAIL. **Step 3:** implementieren. **Step 4:** `cargo test -p weile-app` (inkl. `bindings`) → PASS; `cargo clippy --workspace --all-targets -- -D warnings` sauber.
- [ ] **Step 5:** Commit.

### Task 6: Oberfläche

**Files:**
- Modify: `src/api/types.ts` (`chooseSecondBackupDir(): Promise<BackupStatus | null>`, `resetSecondBackupDir(): Promise<BackupStatus>`, `createLibraryFromBackup(): Promise<OpenLibraryResult | null>` – Rückgabetyp wie `openLibrary`), `src/api/tauri.ts`, `src/api/memory.ts` (wirft „Backups gibt es nur in der Desktop-App“), `src/components/BackupSettings.tsx`, `src/views/LibraryView.tsx`, i18n-Katalog.
- Test: `src/components/BackupSettings.test.tsx`, `src/views/library.test.tsx`

Verhalten:
- `BackupSettings`: Abschnitt „Zweiter Sicherungsort“. Ohne Ordner: kurzer Text „Eine Kopie jeder Sicherung in einem zweiten Ordner, z. B. in einem Cloud-Ordner. Schützt, wenn die Platte ausfällt.“ + Knopf „Zweiten Sicherungsort wählen …“. Mit Ordner: Pfad, ggf. „Wird von <Dienst> hochgeladen“, „Letzte Kopie: <Datum, Uhrzeit>“, Knöpfe „Ändern …“, „Entfernen“ (entfernt nur die Einstellung; Text „Die Dateien im Ordner bleiben.“). `stale` → Hinweis `wl-hint--error` „Seit mehr als 3 Tagen keine Kopie am zweiten Sicherungsort.“; `error` → rot.
- `LibraryView`: Knopf „Bibliothek aus Sicherung anlegen …“ neben „Andere Bibliothek öffnen …“, Ergebnis wie `openLibrary` behandeln (`handleOpen`).

- [ ] **Step 1: Tests:** `shows_choose_button_without_second_dir`; `shows_service_and_last_copy`; `stale_shows_warning`; `error_is_shown`; `reset_calls_api`; in `library.test.tsx`: `create_from_backup_switches_library` (Fake-API liefert `opened` → `onSwitched` aufgerufen).
- [ ] **Step 2:** `npx vitest run src/components/BackupSettings.test.tsx src/views/library.test.tsx` → FAIL.
- [ ] **Step 3:** Implementieren.
- [ ] **Step 4:** `npm test` und `npm run typecheck` → PASS.
- [ ] **Step 5:** Commit.

### Task 7: Dokumentation

**Files:** `docs/ARCHITECTURE.md` (6.11 „Backups“: Unterabschnitt „Zweiter Sicherungsort“ mit Umsetzungsstand, Kennung, Wiederherstellen), `docs/OPEN_ITEMS.md` (neuer F-Eintrag: nicht mit echtem Sync-Dienst getestet; ob hochgeladen, sieht Weile nicht; Papierkorb des Dienstes hält gelöschte Sicherungen länger; Anhänge im zweiten Ordner werden nie aufgeräumt; ältere Sicherungen ohne Kennung werden nicht kopiert), `README.md` (Punkt in der Statusliste), `CHANGELOG.md`.

- [ ] **Step 1:** Texte schreiben. **Step 2:** `cargo test --workspace` und `npm test` → PASS. **Step 3:** Commit.
