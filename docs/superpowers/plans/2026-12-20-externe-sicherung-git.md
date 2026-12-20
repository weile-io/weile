# Externe Sicherung per Git – Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Weile pusht nach jeder geprüften Datenbank-Sicherung den jüngsten Stand (Datenbank, Anhänge, Markdown zum Lesen) als einzelnen Commit per Force-Push in ein Git-Remote, damit ein Plattenausfall nichts kostet.

**Architecture:** Neue Crate `crates/weile-offsite` (ohne Tauri, wie `weile-mail`) baut mit `git2` in `<Backup-Ordner>/git/` (bare) einen Commit ohne Eltern auf `refs/heads/weile-backup` und pusht ihn. `src-tauri/src/offsite.rs` hält Token (Schlüsselbund), stößt den Push im Hintergrund an, sobald die neueste lokale Sicherung noch nicht gepusht ist, und liefert den Status an `OffsiteSettings.tsx`.

**Tech Stack:** Rust, `git2` 0.22 (`vendored-libgit2`, `https`, `vendored-openssl`), `keyring` (schon da), React + TypeScript, vitest.

**Spec:** `docs/superpowers/specs/2026-12-20-externe-sicherung-git-design.md`

## Global Constraints

- Zweig im Remote: `weile-backup`; jeder Commit **ohne Eltern**, Push immer mit `+refs/heads/weile-backup:refs/heads/weile-backup`.
- Baum des Commits: `weile.db`, `attachments/<ab>/<hash>.<ext>` (wie in der Bibliothek), `markdown/<name>.md`.
- Nur `https://`-URLs (in Tests zusätzlich `file://` über eine eigene Funktion, nicht über die UI). URLs mit Benutzer/Passwort darin (`https://u:p@…`) werden abgelehnt.
- Token nur im Schlüsselbund, Dienst `<identifier>.offsite-backup`; Einstellungen in `settings` unter `offsiteBackup` (Konfig) und `offsiteBackupStatus` (Status). Beide Schlüssel nur vom Backend schreibbar (`is_protected`).
- Hinweis „veraltet“, wenn der letzte erfolgreiche Push älter als **3 Tage** ist (`STALE_MS = 3 * 86_400_000`).
- Alle Texte zweisprachig mit `tr!` (Rust) bzw. `t()` (TS), Deutsch zuerst.
- Höchstens ein Push gleichzeitig; Push nie im UI-Thread und nie mit gehaltenem Store-Lock.

## Review Focus

1. **Token falsch/abgelaufen (401/403):** verständliche Meldung im Status, kein Wiederholen schneller als die stündliche Prüfung — Test in Task 3 (Fehlertext-Übersetzung) und Task 5 (kein zweiter Versuch innerhalb derselben Prüfung).
2. **Offline/Remote nicht erreichbar:** `last_success_at` bleibt erhalten, nur `error` und `last_attempt_at` ändern sich — Test in Task 4.
3. **Datenbank größer als das Remote erlaubt** (GitHub: 100 MB je Datei, Trainingswissen): Fehlermeldung des Servers erscheint im Status — Task 3 reicht die Server-Meldung (`push_update_reference`-Status) durch; Test mit einem Remote, das den Ref ablehnt (Hook `pre-receive` mit `exit 1`).
4. **Wiederherstellen aus dem Klon:** ein ausgecheckter Commit wird von `library::verify_library` akzeptiert — Test in Task 1.
5. **Backup-Ordner gewechselt:** neues `git/` wird angelegt, Push funktioniert ohne Zutun — Test in Task 4 (zwei verschiedene Ordner, gleiches Remote).

---

### Task 1: Crate `weile-offsite` – Schnappschuss als Commit ohne Eltern

**Files:**
- Create: `crates/weile-offsite/Cargo.toml`, `crates/weile-offsite/src/lib.rs`, `crates/weile-offsite/src/snapshot.rs`
- Modify: `Cargo.toml` (workspace `members`)
- Test: `crates/weile-offsite/tests/snapshot.rs`

**Interfaces:**
- Produces:
  - `pub const BRANCH: &str = "weile-backup";`
  - `pub struct Snapshot<'a> { pub db: &'a Path, pub attachments: Option<&'a Path>, pub markdown: &'a [(String, String)] }`
  - `pub fn commit_snapshot(repo_dir: &Path, snap: &Snapshot, now: i64) -> Result<git2::Oid, Error>` — öffnet oder legt `repo_dir` bare an, schreibt Blobs direkt (`Repository::blob_path` für Dateien, kein Index, kein Checkout), Baum per `TreeBuilder`, Commit ohne Eltern, setzt `refs/heads/weile-backup` (force). Autor/Committer `Weile <weile@localhost>`, Zeit `now`, Nachricht `Weile-Sicherung <format_utc(now)>`.
  - `pub enum Error` (thiserror) mit `Git(git2::Error)`, `Io(std::io::Error)`, `Invalid(String)`; `impl Display` liefert übersetzte Texte.

- [ ] **Step 1: Tests schreiben** (`tests/snapshot.rs`): Testdaten mit `weile_core::Store` in einem Temp-Ordner anlegen (ein Dokument, ein Anhang), `backup_now` für eine echte geprüfte `weile-…db`.
  - `commit_has_expected_tree`: Baum enthält `weile.db` (Bytes == Backup-Datei), `attachments/<ab>/<hash>.<ext>`, `markdown/a.md` mit Inhalt `"# A"`.
  - `commit_has_no_parents_also_second_time`: zweimal aufrufen → beide Commits `parent_count() == 0`, Ref zeigt auf den zweiten.
  - `checkout_is_openable_library`: Baum nach Temp-Ordner auschecken (`checkout_tree` in ein frisches Nicht-bare-Repo oder Blobs schreiben) → `weile_core::library::verify_library(dir)` ist `Ok`.
  - `missing_attachments_dir_is_fine`: `attachments: None` → Baum ohne `attachments/`.
- [ ] **Step 2:** `cargo test -p weile-offsite` → schlägt fehl (Crate/Funktion fehlt).
- [ ] **Step 3:** Crate anlegen (`git2 = { version = "0.22", default-features = false, features = ["https", "vendored-libgit2", "vendored-openssl"] }`, `weile-core`, `thiserror`, dev: `tempfile` falls im Workspace, sonst eigener Temp-Ordner wie in `weile-core/tests`), `commit_snapshot` implementieren.
- [ ] **Step 4:** `cargo test -p weile-offsite` → PASS. Zusätzlich `cargo build -p weile-offsite` prüfen, dass libgit2/OpenSSL vendored bauen.
- [ ] **Step 5:** Commit `Externe Sicherung: Schnappschuss als Git-Commit ohne Eltern`.

### Task 2: Markdown-Dateien aus dem Store

**Files:**
- Create: `crates/weile-offsite/src/markdown.rs`
- Test: `crates/weile-offsite/tests/markdown.rs`

**Interfaces:**
- Consumes: `weile_mcp::markdown::{to_markdown, Names}`, `Store::list_all_documents`, `Store::get_document`, `Store::get_meta`.
- Produces: `pub fn markdown_files(store: &weile_core::Store) -> Result<Vec<(String, String)>, Error>` — Paare (Dateiname mit `.md`, Inhalt), sortiert nach Name.

Dateiname: Titel, sonst Ankerzeit `YYYY-MM-DD hh-mm`; mit `weile_core::export::is_safe_name` geprüft, unsichere Zeichen durch `-` ersetzt; Dubletten (ohne Groß/Klein) bekommen ` (2)`, ` (3)`. Kopf: `# <Titel>` und eine Zeile mit Ankerzeit und Tags. Privat-Markierung für Agenten gilt hier **nicht** (eigene Sicherung).

- [ ] **Step 1: Tests:** `deleted_and_trashed_are_left_out`; `duplicate_titles_get_suffix` (zwei „Plan“ → `Plan.md`, `Plan (2).md`); `unsafe_title_is_cleaned` („a/b:c“ → `a-b-c.md`); `untitled_uses_anchor_time`.
- [ ] **Step 2:** Tests laufen lassen → FAIL.
- [ ] **Step 3:** `markdown_files` implementieren.
- [ ] **Step 4:** `cargo test -p weile-offsite markdown` → PASS.
- [ ] **Step 5:** Commit.

### Task 3: Konfiguration, Prüfung der URL und Push

**Files:**
- Create: `crates/weile-offsite/src/config.rs`, `crates/weile-offsite/src/push.rs`
- Test: `crates/weile-offsite/tests/push.rs`

**Interfaces:**
- Produces:
  - `pub const SETTING: &str = "offsiteBackup"; pub const STATUS_SETTING: &str = "offsiteBackupStatus"; pub const STALE_MS: i64 = 3 * 86_400_000;`
  - `#[cfg_attr(feature="ts", derive(ts_rs::TS))] #[serde(rename_all="camelCase", default)] pub struct OffsiteConfig { pub enabled: bool, pub url: String, pub username: String }` (Default: aus, leer, `username` leer = `"git"` beim Push).
  - `#[serde(rename_all="camelCase", default)] pub struct OffsiteStatus { pub last_attempt_at: Option<i64>, pub last_success_at: Option<i64>, pub pushed_backup: Option<String>, pub error: String }`
  - `pub fn validate_url(url: &str) -> Result<(), Error>` — nur `https://`, Host nicht leer, kein `@` vor dem Host.
  - `pub fn push(repo_dir: &Path, url: &str, auth: Option<(&str, &str)>) -> Result<(), Error>` — Remote anonym (`remote_anonymous`), Refspec `+refs/heads/weile-backup:refs/heads/weile-backup`, Anmeldung per `Cred::userpass_plaintext`; höchstens 3 Versuche im Credential-Callback, dann Fehler (sonst Endlosschleife bei falschem Token). Ablehnung über `push_update_reference` (Status `Some(msg)`) → `Error::Rejected(msg)`.
  - `impl Error { pub fn user_message(&self) -> String }` — 401/403/„authentication“ → „Anmeldung beim Git-Server fehlgeschlagen. Ist das Token noch gültig?“ / "Signing in to the Git server failed. Is the token still valid?"; Netzwerk (`ErrorClass::Net`) → „Git-Server nicht erreichbar: …“; `Rejected` → „Der Git-Server hat die Sicherung abgelehnt: <msg>“.

- [ ] **Step 1: Tests:** `validate_url` (`https://github.com/a/b.git` ok; `http://…`, `git@github.com:a/b`, `https://u:p@host/x`, `https://` → Err). `push_to_local_bare_remote` (Remote = `git init --bare` im Temp-Ordner, über eine `#[doc(hidden)] pub fn push_unchecked` mit `file://`; danach `refs/heads/weile-backup` im Remote == lokaler Commit). `second_push_replaces_branch` (zweiter elternloser Commit wird angenommen, Remote-Ref zeigt darauf). `rejected_push_reports_server_message` (Remote mit `hooks/pre-receive` `echo zu gross >&2; exit 1`, chmod +x; nur unter `cfg(unix)`) → `user_message()` enthält „abgelehnt“. `auth_error_message` (`Error::Git` mit Klasse `Http`, Code `Auth`) → Text mit „Token“.
- [ ] **Step 2:** → FAIL.
- [ ] **Step 3:** Implementieren; Feature `ts` wie in `weile-mail/Cargo.toml`.
- [ ] **Step 4:** `cargo test -p weile-offsite` → PASS.
- [ ] **Step 5:** Commit.

### Task 4: Ablauf „sichern und pushen“ mit Status

**Files:**
- Create: `crates/weile-offsite/src/run.rs`
- Test: `crates/weile-offsite/tests/run.rs`

**Interfaces:**
- Consumes: Tasks 1–3, `weile_core::backup::{list, BackupInfo}`.
- Produces:
  - `pub fn pending(store: &Store, backup_dir: &Path) -> Result<Option<BackupInfo>, Error>` — neueste lokale Sicherung, wenn Konfig `enabled` und ihr `file_name != status.pushed_backup`; sonst `None`.
  - `pub struct Prepared { pub repo_dir: PathBuf, pub backup: BackupInfo }`
  - `pub fn prepare(store: &Store, backup_dir: &Path, backup: &BackupInfo, now: i64) -> Result<Prepared, Error>` — erzeugt Markdown und Commit (braucht den Store; danach kein Lock mehr nötig). Anhänge aus `<backup_dir>/attachments` (vom Backup gespiegelt, unveränderlich).
  - `pub fn finish(store: &Store, backup: &BackupInfo, result: Result<(), Error>, now: i64) -> OffsiteStatus` — schreibt `STATUS_SETTING`: immer `last_attempt_at = now`; Erfolg: `last_success_at = now`, `pushed_backup = Some(file_name)`, `error = ""`; Fehler: `error = user_message()`, Rest unverändert.
  - `pub fn load_config(store) -> OffsiteConfig`, `pub fn load_status(store) -> OffsiteStatus`, `pub fn save_config(store, &OffsiteConfig) -> Result<(), Error>` (ruft `validate_url`, wenn `enabled`).

- [ ] **Step 1: Tests:** `pending_none_when_disabled`; `pending_after_new_backup` (nach `finish(Ok)` → `None`; neue Sicherung → `Some`); `failure_keeps_last_success` (erst Erfolg bei t1, dann Fehler bei t2 → `last_success_at == t1`, `error` gesetzt, `pushed_backup` unverändert); `new_backup_dir_starts_fresh_repo` (zweiter Backup-Ordner, gleiches bare Remote → Push klappt, Remote-Ref neu).
- [ ] **Step 2:** → FAIL. **Step 3:** implementieren. **Step 4:** PASS. **Step 5:** Commit.

### Task 5: Desktop-App – Schlüsselbund, Hintergrund-Push, Befehle

**Files:**
- Create: `src-tauri/src/offsite.rs`
- Modify: `src-tauri/Cargo.toml` (`weile-offsite`, Dev-Feature `ts`), `src-tauri/src/lib.rs` (Modul, `is_protected` für beide Schlüssel, Befehle registrieren, `offsite::start` neben `backups::start`, nach `backup_now`/`choose_backup_dir` `offsite::kick(&app)`), `src-tauri/src/backups.rs` (stündliche Schleife ruft danach `offsite::kick`), `src-tauri/src/bindings.rs` (`OffsiteConfig`, `OffsiteStatus`, `OffsiteInfo`), `src/api/generated.ts` (neu erzeugen).

**Interfaces:**
- Produces (Tauri-Befehle, `camelCase` über serde):
  - `offsite_info() -> OffsiteInfo { config: OffsiteConfig, status: OffsiteStatus, has_token: bool, keyring_error: Option<String>, stale: bool, running: bool }` — `stale = enabled && (last_success_at None oder älter als STALE_MS)`.
  - `save_offsite(input: { config: OffsiteConfig, token: Option<String> }) -> OffsiteInfo` — speichert, Token in den Schlüsselbund (`None` = unverändert), dann `kick`.
  - `push_offsite_now() -> OffsiteInfo` — startet Push für die neueste Sicherung auch ohne neue (setzt dafür `pushed_backup` nicht voraus).
  - `remove_offsite() -> OffsiteInfo` — Konfig leeren, Token löschen, Status leeren; Remote bleibt unangetastet (Hinweis in der UI).
  - Event `offsite-changed` nach jedem Ende eines Pushs.
  - `pub fn kick<R: Runtime>(app: &AppHandle<R>)` — `AtomicBool` als Sperre; läuft schon einer → nichts tun. Ablauf im Thread: Lock → `pending` + `prepare` → Lock frei → `push` → Lock → `finish` → Event. Bei Fehler zusätzlich `backups::add_warning`.
- Schlüsselbund-Code aus `mail.rs` (`keyring_message`, `blocking`) in ein kleines gemeinsames Modul `src-tauri/src/keychain.rs` ziehen statt kopieren; `mail.rs` nutzt es danach.

- [ ] **Step 1: Tests** (Rust, in `offsite.rs`, ohne Tauri-Runtime: die reine Funktion `fn info_from(config, status, has_token, now) -> OffsiteInfo`): `stale_after_three_days` (Erfolg vor 3 Tagen + 1 ms → `stale`; vor 2 Tagen → nicht), `not_stale_when_disabled`, `stale_when_never_succeeded`. `cargo test -p weile-app bindings` mit `WEILE_UPDATE_BINDINGS=1`, dann ohne → PASS.
- [ ] **Step 2:** → FAIL. **Step 3:** implementieren. **Step 4:** `cargo test -p weile-app` → PASS; `cargo clippy --workspace -- -D warnings` sauber.
- [ ] **Step 5:** Commit.

### Task 6: Oberfläche – Einstellungen und Backup-Ansicht

**Files:**
- Create: `src/components/OffsiteSettings.tsx`, `src/components/OffsiteSettings.test.tsx`
- Modify: `src/api/types.ts` (`offsiteInfo`, `saveOffsite`, `pushOffsiteNow`, `removeOffsite`, `onOffsiteChanged`), `src/api/tauri.ts`, `src/api/memory.ts` (Info: deaktiviert, `null`-Rückgabe bzw. Fehler „Gibt es nur in der Desktop-App“ wie bei Backups), `src/views/SettingsView.tsx` (`DataSettings`: Abschnitt „Externe Sicherung“ unter „Backups“), `src/components/BackupSettings.tsx` (Zeile „Zuletzt extern gesichert: …“ bzw. Warnhinweis bei `stale`), i18n-Einträge.

Verhalten (Muster `MailSettings.tsx`): Felder URL, Benutzername (optional, Platzhalter „git“), Token (leer = unverändert, zeigt „gespeichert“), Schalter „Aktiv“, Knöpfe „Speichern“, „Jetzt hochladen“, „Entfernen …“ (mit Bestätigung, Text: „Das Repository selbst bleibt bestehen.“). Statuszeile: letzter Erfolg (Datum/Uhrzeit), Fehler rot. Hinweistexte: „Nutze ein **privates** Repository. Dort liegt deine komplette Bibliothek unverschlüsselt.“ und „Wiederherstellen: Repository klonen, dann „Andere Bibliothek öffnen …“ und den Ordner wählen.“

- [ ] **Step 1: Tests** (vitest + Testing Library, Fake-API wie `BackupSettings.test.tsx`): `saves_config_and_token`; `empty_token_keeps_existing` (`saveOffsite` mit `token: null`); `shows_error_from_status`; `stale_warning_in_backup_settings` (Status mit `stale: true` → Text „Seit mehr als 3 Tagen nicht extern gesichert“); `remove_asks_for_confirmation`.
- [ ] **Step 2:** `npx vitest run src/components/OffsiteSettings.test.tsx` → FAIL.
- [ ] **Step 3:** implementieren.
- [ ] **Step 4:** `npm test` und `npm run typecheck` → PASS.
- [ ] **Step 5:** Commit.

### Task 7: Dokumentation

**Files:** `docs/ARCHITECTURE.md` (6.11: Unterabschnitt „Externe Sicherung per Git“ mit Umsetzungsstand), `docs/OPEN_ITEMS.md` (neuer F-Eintrag: nicht gegen echtes GitHub/Gitea geprüft; Zeitpunkt der Server-GC für gelöschte Daten liegt beim Anbieter; kein SSH; keine Verschlüsselung), `README.md` (ein Punkt in der Statusliste), `CHANGELOG.md`.

- [ ] **Step 1:** Texte schreiben. **Step 2:** `cargo test --workspace` und `npm test` ein letztes Mal → PASS. **Step 3:** Commit.
