# Sync Etappe 3a – Netzkern: Implementierungsplan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Zwei oder drei Weile-Bibliotheken koppeln sich über eine verschlüsselte, gegenseitig
authentifizierte TCP-Verbindung, eine tritt per Schnappschuss bei, danach gleichen sie sich laufend
ab (Pakete, Anhänge, Prüfung mit Reparatur). Alles in Tests über `127.0.0.1`, noch ohne
Oberfläche, mDNS und Schlüsselbund (das ist Etappe 3b).

**Architecture:** Neue Crate `crates/weile-sync` (tokio, rustls) nach dem Muster von `weile-mcp`:
`start(shared, config) -> Running`, Zugriff auf die Bibliothek über `Arc<Mutex<Store>>`. Sie kennt
nur Rahmen, Nachrichten, Kopplung, Sitzung, Beitritt, Anhänge und Prüfung; alle Regeln des
Zusammenführens bleiben in `weile-core::sync`. `weile-core` bekommt vorher die Voraussetzungen aus
den Nachträgen von Etappe 2 (Härtung, Tempo, Mengen 4.10, Kalender 4.11, Anhang-Metadaten,
Gegenstellen, Schnappschuss).

**Tech Stack:** Rust, rusqlite 0.43, tokio 1.5x, rustls 0.23 (Krypto aws-lc-rs wie in `src-tauri`,
ARCHITECTURE 6.19), tokio-rustls 0.26, rcgen 0.14, sha2, serde_json, base64.

**Spec:** `docs/superpowers/specs/2026-12-21-sync-design.md` (Abschnitte 2 Gegenstellen, 4.8–4.11,
7, 8, 9 ohne Oberfläche, 11, 12, Etappe 3). Aufbauend auf
`docs/superpowers/plans/2026-12-21-sync-etappe-2-zusammenfuehren.md`, insbesondere „Nachträge aus
der Umsetzung“ und „Nachträge aus der Abschlussprüfung“, sowie `docs/OPEN_ITEMS.md` 2k.

## Abweichungen von der Spec (Entscheidungen dieses Plans, vom Nutzer zu bestätigen)

1. **Etappe 3 wird geteilt.** 3a (dieser Plan): alles, was ohne Oberfläche und Betriebssystem
   prüfbar ist. 3b (eigener Plan danach): mDNS (`mdns-sd`), Seite „Sync“ in den Einstellungen,
   Status in der Kopfzeile, privater Schlüssel im Schlüsselbund, Port-Einstellung, Hinweise zu
   macOS „Lokales Netzwerk“ und Windows-Firewall, Einbindung in `src-tauri`. 3b braucht lokale
   Builds und echte Geräte; 3a läuft vollständig im Container.
2. **Kopplungscode mit Festlegung (Commitment).** Die Spec leitet den sechsstelligen Code nur aus
   beiden öffentlichen Schlüsseln ab. Das lässt sich angreifen: Wer in der Mitte sitzt, erzeugt so
   lange Schlüssel, bis die sechs Ziffern passen (rund 10⁶ Versuche). Bluetooth-Zahlenvergleich und
   ZRTP (RFC 6189) verhindern das, indem eine Seite ihren Zufallswert festlegt, bevor sie den der
   anderen sieht; der Angreifer hat dann genau einen Versuch (1 : 10⁶). Ablauf in Aufgabe 9.
3. **TLS 1.3 mit festgenagelten, selbst signierten Schlüsseln** (Modell Syncthing: Geräte-ID =
   SHA-256 über den Schlüssel), nicht Noise. rustls ist schon im Projekt; bei `snow` (Noise) ist
   der Pflegezustand unklar.
4. **Kalender-Abos, Termin-Notizen, `mail_imports`, `reminders_sent` schon jetzt** (Spec: 4.10 in
   Etappe 2/3, 4.11 in Etappe 5). Ohne sie legt man für denselben Termin auf dem zweiten Gerät eine
   zweite Notiz an (Abschlussprüfung Etappe 2). Kalender-Abos werden **zeilenweise** (höherer HLC
   gewinnt), nicht feldweise zusammengeführt: Name und Adresse ändern sich selten gleichzeitig.
5. **R9 entschieden: unerfüllbare Wünsche merken**, keine Schonfrist. Liefern alle verbundenen
   Gegenstellen zu einem gewünschten Objekt nichts Neues, wird es mit dem Fingerabdruck seiner
   Versionen gemerkt und erst wieder gewünscht, wenn sich die Versionen ändern. Begründung: Der
   Verlust entsteht nur, wenn auf diesem Gerät ausdrücklich „Endgültig löschen“ gewählt wurde.
6. **`gc_attachments` im Verbund** löscht nur direkt nach einem vollständigen Abgleich mit allen
   gekoppelten Geräten (beide Richtungen bestätigt), sonst nichts (Spec 4.8: „erst nach
   vollständigem Abgleich“).

## Global Constraints

- Keine sichtbare Änderung in Oberfläche, MCP-Tools oder Export; `src-tauri` bleibt unverändert.
- Neue Crates **nur** in `crates/weile-sync`: `rustls = "0.23"` (Standard-Provider aws-lc-rs),
  `tokio-rustls = "0.26"`, `rcgen = "0.14"`. Sonst nur, was der Workspace schon nutzt (tokio,
  tokio-util, base64, sha2, serde, serde_json, uuid, getrandom). Baut aws-lc-sys im Container
  nicht: anhalten und melden, nicht auf einen anderen Provider ausweichen.
- Schema-Version danach: **18** (`crates/weile-core/migrations/0018_sync_net.sql`).
- Protokollversion **1**. Rahmen: 4 Byte Länge (Big Endian) + JSON (UTF-8), höchstens
  16 MiB (`16 * 1024 * 1024`); größere Rahmen beenden die Verbindung. Anhang-Stücke 1 MiB.
- Nur TLS 1.3, beide Seiten weisen ein Zertifikat vor. Gegenstelle erkannt am **Fingerabdruck** =
  SHA-256 über das DER von SubjectPublicKeyInfo, hex klein, 64 Zeichen. Außerhalb der Kopplung
  wird jeder Fingerabdruck abgewiesen, der nicht in `sync_peers` steht, **bevor** eine
  Sync-Nachricht gelesen wird.
- Gerätekennung bleibt `deviceId` aus `device.json`; der Fingerabdruck ist davon getrennt.
- Kopplungscode: 6 Ziffern mit führenden Nullen, Festlegung wie in Aufgabe 9.
- Uhrenhinweis ab einer Abweichung von **300_000 ms** (5 min) in der Begrüßung.
- Gelauscht wird nur nach `weile_sync::start`; ohne Aufruf öffnet nichts einen Port.
- Alle Regeln aus Etappe 2 gelten weiter (HLC `(wall_ms << 16) | counter`, Reihenfolge
  `(hlc, origin_device, uid)`, Kausalität nur über `bases`, Deckung über `known`, Gerät `""`
  nie in Paketen, Zukunftsgrenze 1 Tag).
- Protokoll-Arten danach genau: `block`, `structure`, `document`, `person`, `deletion`,
  `calendar`, `event_note`, `mail_import`, `reminder`, `attachment`.
- Kommentare, Fehlertexte (über `tr!`, Deutsch und Englisch) und Commit-Nachrichten auf Deutsch.
  Commits enden mit `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>` und
  `Claude-Session: https://claude.ai/code/session_01Ru8SfBwjEUEfNiX5F1V75z`.
- Jede Aufgabe endet mit grünem `cargo test -p weile-core -p weile-mcp -p weile-sync`,
  `cargo clippy -p weile-core -p weile-mcp -p weile-sync --all-targets -- -D warnings` und
  `cargo fmt -p weile-core -p weile-mcp -p weile-sync --check`. Eine Testauswahl pro cargo-Lauf.
  Netztests binden nur `127.0.0.1:0`.

## Review Focus

1. **Verbindung reißt mitten im Paket oder Anhang ab** → nach dem Wiederverbinden geht es dort
   weiter; nichts doppelt, nichts fehlt, Prüfwerte gleich → Tests in Aufgabe 10 und 11.
2. **Fremdes Gerät oder Angreifer in der Mitte** → nicht gekoppelter Schlüssel wird vor jedem
   Datenaustausch abgewiesen; bei einer Weiterleitung während der Kopplung zeigen beide Seiten
   verschiedene Codes → Tests in Aufgabe 9 und 13.
3. **Verschiedene Weile-Versionen** → nichts wird übertragen, Status „pausiert“ mit beiden
   Versionen; lokale Änderungen sammeln sich und gehen nach dem Angleichen raus → Test in Aufgabe 8.
4. **Großer oder beschädigter Anhang** (mehrere MiB, ein Stück verfälscht) → Hash passt nicht,
   Stück wird verworfen und neu angefordert, Datei erscheint erst vollständig → Test in Aufgabe 11.
5. **Bearbeiten während verbunden** → Änderung ist in höchstens 2 s drüben, auch bei drei Geräten
   über ein mittleres weitergereicht → Test in Aufgabe 10.

---

### Task 1: Härtung des Einspielens

**Files:**
- Modify: `crates/weile-core/src/sync/package.rs`, `crates/weile-core/src/sync/record.rs`,
  `crates/weile-core/src/sync/tree.rs`
- Test: `crates/weile-core/tests/sync_exchange.rs`, Unit-Tests in `tree.rs`

**Interfaces:**
- Produces: `import_changes` weist ein Paket ab (`Error::Invalid`, nichts eingespielt), wenn für
  ein Gerät `g` mit Einträgen `covers[g] < max(seq der Einträge von g)` gilt. Eine Ersetzung
  (`Stored::Replaced`: gleiche `uid`, höhere `rev`) muss ihr Objekt behalten (`document_id`,
  `block_id` bzw. `person_id` gleich), sonst `Error::Invalid`. `merge_structure` schneidet vor der
  LCS gemeinsamen Anfang und gemeinsames Ende der Geschwisterlisten ab.

- [ ] **Step 1: Write the failing tests:** `rejects_covers_below_delivered_seq` (Paket mit
  `covers` um 1 zu klein → Err, Vektor und Prüfwert unverändert), `rejects_replacement_moving_block`
  (Ersetzung mit anderer `block_id` → Err), `lcs_trims_common_ends` (Unit-Test: 5.000 Geschwister,
  einer verschoben → Ergebnis wie ohne Abschneiden; die LCS-Tabelle hat höchstens
  `(k+1)²` Zellen für die `k` Mittelstücke, geprüft über einen `#[cfg(test)]`-Zähler).
- [ ] **Step 2: Run** `cargo test -p weile-core --test sync_exchange` → neue Tests FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** → PASS, Global-Constraints-Prüfungen grün.
- [ ] **Step 5: Commit** „Sync: Pakete und Ersetzungen prüfen, LCS kürzen“.

### Task 2: Einspielen mit kurzer Historie

**Files:**
- Modify: `crates/weile-core/src/sync/materialize.rs`, `crates/weile-core/src/store.rs`
  (`reindex_linking` aufrufen)
- Test: `crates/weile-core/src/sync/materialize.rs` (Unit), `crates/weile-core/tests/sync_exchange.rs`

**Interfaces:**
- Produces: `materialize_document` liest Strukturbäume und Blockinhalte nur von Köpfen, gemeinsamer
  Basis und Waisen-Kandidaten (R4); die übrigen Versionen nur als `VersionNode` (uid, rev, bases,
  hlc, origin). `reindex_linking` läuft nur, wenn sich `title` oder `deleted_at` der Zeile in
  `documents` geändert haben. `#[doc(hidden)] pub fn Store::materialize_stats() -> MaterializeStats
  { pub trees_parsed: u64, pub blocks_parsed: u64 }` (Zähler seit Öffnen, nur für Tests).

- [ ] **Step 1: Write the failing tests:** `import_parses_only_heads` (Dokument mit 300
  Strukturversionen und 200 Blöcken mit je 5 Versionen, eingespielt; dann eine fremde Änderung an
  einem Block → Differenz von `trees_parsed` ≤ 3, von `blocks_parsed` ≤ 3 für diesen Block plus
  Basis), `linking_not_reindexed_without_title_change` (Dokument mit 20 verlinkenden Dokumenten,
  fremde Blockänderung → deren `updated_at` und Suchtext unverändert; fremde Titeländerung → ihre
  Linkanzeige zeigt den neuen Titel).
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement.** **Step 4: Run** → PASS, alle
  Eigenschaftstests grün (sie sichern, dass der Stand gleich bleibt).
- [ ] **Step 5: Commit** „Sync: Einspielen liest nur Köpfe und Basis“.

### Task 3: Migration 0018, Mengen und Anhang-Metadaten im Protokoll (4.10 ohne Termine, 4.8)

**Files:**
- Create: `crates/weile-core/migrations/0018_sync_net.sql`
- Modify: `crates/weile-core/src/db.rs`, `crates/weile-core/src/sync/log.rs`,
  `crates/weile-core/src/sync/record.rs`, `crates/weile-core/src/sync/digest.rs`,
  `crates/weile-core/src/sync/stamp.rs` (`claim_unassigned`), Schreibstellen in
  `reminders.rs`/`mail`-Import/`attachments.rs` (wo `reminders_sent`, `mail_imports`,
  `attachments` beschrieben werden)
- Test: `crates/weile-core/tests/sync_sets.rs`

**Interfaces:**
- Produces:
  - Migration: `sync_changes.kind` CHECK um `calendar`, `event_note`, `mail_import`, `reminder`,
    `attachment` erweitert (Tabelle neu bauen wie in 0017). `reminders_sent`, `mail_imports`,
    `attachments` bekommen `uid TEXT` (UNIQUE), `origin_device TEXT NOT NULL DEFAULT ''`,
    `hlc INTEGER NOT NULL DEFAULT 0`; Bestand: `uid` zufällige Hex-Kennung wie in 0016, `hlc` aus
    der vorhandenen Zeitspalte (`sent_at`, `imported_at`, `created_at`) `<< 16`.
    `mail_imports.document_id` ohne Fremdschlüssel (nichts setzt sie mehr auf NULL).
    Neue Tabellen aus Aufgabe 4, 5 und 6 stehen ebenfalls in dieser Migration.
  - `ChangeKind::{Calendar, EventNote, MailImport, Reminder, Attachment}` (serde klein, `as_str`
    = Spaltenwert oben).
  - Jede lokale neue Zeile wird mit `log_change(kind, uid, 1, hlc)` protokolliert. Mengenzeilen
    sind unveränderlich (`rev` immer 1).
  - Einspielen: Vereinigung. `reminders_sent` nach Primärschlüssel, `mail_imports` nach
    `message_key` (bei zwei Zeilen gilt die `document_id` der Zeile mit kleinerem
    `(hlc, origin_device, uid)`), `attachments` nach `hash` (Metadaten der kleineren
    `(hlc, origin_device, uid)`). Eine schon vorhandene Zeile mit gleichem Schlüssel und anderer
    `uid` bleibt als zweiter Datensatz im Protokoll (für Weiterleitung und Prüfwerte), der
    sichtbare Zustand folgt der Regel.
  - Prüfwerte: Objektschlüssel `rem:<document_id>:<block_id>:<due_at>`, `mail:<message_key>`,
    `att:<hash>` mit `s` = Zustand nach der Regel (bei `att` zusätzlich `"present": bool`, ob die
    Datei liegt) und `v` = sortierte `uid:1` aller Datensätze dieses Schlüssels.
  - `claim_unassigned` ordnet auch diese Tabellen zu.

- [ ] **Step 1: Write the failing tests** (Hilfen wie in `sync_exchange.rs`):
  `reminder_sent_on_one_device_counts_on_both` (A verschickt Erinnerung, `sync` → B schickt sie
  nicht erneut: die Abfrage fälliger Erinnerungen auf B liefert sie nicht),
  `mail_import_dedup_across_devices` (dieselbe `message_key` offline auf beiden importiert → nach
  `sync` eine sichtbare Zeile, `document_id` der früheren; beide Notizen bleiben),
  `attachment_metadata_travels` (Anhang auf A, `sync` → `attachments`-Zeile auf B,
  `att:`-Prüfwert unterscheidet sich nur in `present`), `migration_18_backfills_uids`
  (Bestandszeilen bekommen eindeutige `uid`, `hlc` > 0), `sets_converge_in_property_run`
  (Eigenschaftstest aus Etappe 2 um zufällige Erinnerungen und Mail-Importe erweitert, 30 Seeds).
- [ ] **Step 2: Run** `cargo test -p weile-core --test sync_sets` → FAIL.
- [ ] **Step 3: Implement.** **Step 4: Run** → PASS, Global-Constraints-Prüfungen grün.
- [ ] **Step 5: Commit** „Sync: Erinnerungen, Mail-Importe und Anhang-Metadaten abgleichen“.

### Task 4: Kalender-Abos und Termin-Notizen (4.10, 4.11)

**Files:**
- Modify: `crates/weile-core/migrations/0018_sync_net.sql`, `crates/weile-core/src/calendar.rs`,
  `crates/weile-core/src/sync/record.rs`, `crates/weile-core/src/sync/digest.rs`,
  `crates/weile-core/src/sync/materialize.rs` (`remove_state`)
- Test: `crates/weile-core/tests/sync_calendar.rs`

**Interfaces:**
- Produces:
  - `calendars` bekommt `origin_device`, `hlc`, `rev`, `deleted_at INTEGER` (Abo entfernen setzt
    `deleted_at`, `calendar_events` und Abrufstatus bleiben lokal und werden nicht übertragen).
    Übertragen: `id, name, url, created_at, deleted_at, origin_device, hlc, rev`. Einspielen:
    Zeile mit höherem `(hlc, origin_device, id)` gewinnt.
  - **Gleiche Adresse:** Zwei nicht entfernte Abos mit gleicher `calendar::normalize_url` sind
    eins; es gilt das mit kleinerem `(hlc, origin_device, id)` („kanonisch“). `pub(crate) fn
    canonical_calendar(conn, id) -> Result<String>`. Das andere zeigt keine Termine, sein
    Zwischenspeicher wird verworfen, Abfragen über Termine und `event_notes` gehen über die
    kanonische Kennung. `add_calendar` mit einer schon abonnierten Adresse gibt das vorhandene Abo
    zurück statt ein zweites anzulegen.
  - `event_notes` neu gebaut: Primärschlüssel `(calendar_id, uid, instance, document_id)`, **kein**
    Fremdschlüssel mehr (nichts kaskadiert), dazu `row_uid TEXT UNIQUE`, `origin_device`, `hlc`.
    Vereinigung beim Einspielen. Zeilen, deren Dokument fehlt oder im Papierkorb liegt, zählen
    beim Lesen nicht.
  - Termin mit mehreren Notizen: Der Termin verweist auf die Notiz mit kleinerem
    `(hlc, origin_device, row_uid)`. `pub fn Store::event_note_siblings(&self, document_id: &str)
    -> Result<Vec<String>>` liefert die anderen Notizen desselben Termins (für den Hinweis „Zu
    diesem Termin gibt es 2 Notizen“ in Etappe 4).
  - Prüfwerte: `cal:<id>` (Zustand ohne Abrufstatus), `evn:<calendar_id>:<uid>:<instance>`
    (sortierte Zeilen).
  - `remove_state` löscht keine Zeilen mehr aus `event_notes` oder `mail_imports` (durch den
    Wegfall der Fremdschlüssel erfüllt; Test sichert es).

- [ ] **Step 1: Write the failing tests:** `same_url_offline_on_both_gives_one_calendar`
  (gleiche Adresse mit anderer Schreibweise laut `normalize_url` offline auf A und B, `sync` →
  `calendars()` zeigt auf beiden ein Abo mit derselben Kennung; Termine nach Abruf je einmal),
  `add_calendar_same_url_returns_existing`, `event_note_travels_and_links`
  (Notiz zum Termin auf A, `sync` → auf B ist der Termin nicht mehr blass),
  `two_notes_same_event_both_kept` (beide offline → nach `sync` zwei Notizen, Termin verweist auf
  die frühere, `event_note_siblings` nennt jeweils die andere),
  `hidden_document_keeps_event_link` (Löschabfrage blendet das Dokument aus, „Behalten“ → Termin
  verweist wieder darauf), `calendar_rename_last_writer_wins`.
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement.** **Step 4: Run** → PASS.
- [ ] **Step 5: Commit** „Sync: Kalender-Abos und Termin-Notizen abgleichen“.

### Task 5: Unerfüllbare Wünsche, Anhänge holen und aufräumen (R9, 4.8)

**Files:**
- Modify: `crates/weile-core/migrations/0018_sync_net.sql`, `crates/weile-core/src/sync/deletion.rs`,
  `crates/weile-core/src/attachments.rs`, `crates/weile-core/src/sync/package.rs`
- Test: `crates/weile-core/tests/sync_deletion.rs`, `crates/weile-core/tests/sync_sets.rs`

**Interfaces:**
- Produces:
  - Tabelle `sync_unservable(target_kind TEXT, target_id TEXT, fingerprint TEXT,
    PRIMARY KEY (target_kind, target_id))`, nicht übertragen. Fingerabdruck = SHA-256 hex über die
    sortierten `"<uid>:<rev>"` aller Versionen des Ziels.
  - `pub fn Store::mark_unservable(&mut self, objects: &[SyncObject]) -> Result<()>`;
    `wanted_objects` lässt ein Ziel aus, solange sein Fingerabdruck dem gemerkten gleicht.
  - `pub fn Store::missing_attachments(&self) -> Result<Vec<String>>`: Hashes, auf die ein Block
    oder eine Blockversion verweist und deren Datei fehlt, sortiert.
  - `pub fn Store::store_attachment_file(&mut self, hash: &str, src: &Path) -> Result<()>`:
    prüft SHA-256 der Datei gegen `hash` (sonst `Error::Invalid`), verschiebt sie an ihren Platz;
    Metadaten müssen schon da sein (Aufgabe 3), sonst `Error::NotFound`.
  - `pub fn Store::gc_attachments_synced(&mut self, all_peers_in_sync: bool) -> Result<Vec<String>>`:
    ohne gekoppelte Geräte wie `gc_attachments`; mit gekoppelten nur bei `all_peers_in_sync`, sonst
    leer. Löscht nie einen Hash, der noch in `attachments` einer unvollständig empfangenen Version
    steht (`missing_attachments` oder `wanted_objects` nicht leer → nichts löschen).
  - `import_changes` mit `removed` nicht leer und `answer_purge_question(keep = false)` rufen
    `gc_attachments_synced(false)` (also nur ohne Verbund sofort wirksam).

- [ ] **Step 1: Write the failing tests:** `unservable_want_is_not_repeated` (R9-Fall aus
  `keep_first_then_purge` nachgestellt, bis `wanted_objects` ein unerfüllbares Ziel hat →
  `mark_unservable` → leer; neue Version des Ziels kommt an → wieder gewünscht),
  `missing_attachment_listed_and_stored` (Version mit Anhang ohne Datei → `missing_attachments`
  nennt den Hash; `store_attachment_file` mit falscher Datei → Err, mit richtiger → Liste leer),
  `gc_waits_for_full_sync` (gekoppeltes Gerät eingetragen, verwaister Anhang →
  `gc_attachments_synced(false)` löscht nichts, `(true)` löscht ihn).
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement.** **Step 4: Run** → PASS.
- [ ] **Step 5: Commit** „Sync: Unerfüllbare Wünsche merken, Anhänge holen und sicher aufräumen“.

### Task 6: Gegenstellen, Schnappschuss, Sicherungen im Verbund (9)

**Files:**
- Modify: `crates/weile-core/migrations/0018_sync_net.sql`, `crates/weile-core/src/backup.rs`,
  `crates/weile-core/src/library.rs`
- Create: `crates/weile-core/src/sync/peers.rs`
- Test: `crates/weile-core/tests/sync_peers.rs`

**Interfaces:**
- Produces:
  - Tabelle `sync_peers(device_id TEXT PRIMARY KEY, name TEXT NOT NULL, fingerprint TEXT NOT NULL
    UNIQUE, address TEXT NOT NULL DEFAULT '', acked TEXT NOT NULL DEFAULT '{}', last_seen INTEGER,
    last_sync INTEGER, last_error TEXT NOT NULL DEFAULT '', app_version TEXT NOT NULL DEFAULT '',
    schema_version INTEGER NOT NULL DEFAULT 0, paired_at INTEGER NOT NULL)`. Nicht übertragen.
    `acked` = Versionsvektor, den die Gegenstelle zuletzt bestätigt hat.
  - `#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)] pub struct SyncPeer { pub device_id:
    String, pub name: String, pub fingerprint: String, pub address: String, pub acked:
    BTreeMap<String, i64>, pub last_seen: Option<i64>, pub last_sync: Option<i64>, pub last_error:
    String, pub app_version: String, pub schema_version: i64, pub paired_at: i64 }`.
  - `Store::{sync_peers() -> Result<Vec<SyncPeer>>, add_sync_peer(&mut self, &SyncPeer) ->
    Result<()>, remove_sync_peer(&mut self, device_id: &str) -> Result<()>,
    update_sync_peer(&mut self, &SyncPeer) -> Result<()>, peer_by_fingerprint(&self, fp: &str) ->
    Result<Option<SyncPeer>>, leave_sync(&mut self) -> Result<()>}` (`leave_sync` leert
    `sync_peers` und `sync_unservable`).
  - `pub fn Store::sync_snapshot(&self, target: &Path, reset_settings: &[&str]) -> Result<()>`:
    `VACUUM INTO`, danach in der Kopie die genannten Einstellungen löschen und `sync_peers` leeren.
  - `pub fn library::join_from_snapshot(snapshot: &Path, attachments_src: Option<&Path>, db_dir:
    &Path, backups_dir: &Path, now: i64) -> Result<JoinReport>`: Sicherung „vor-sync“ der bisherigen
    Bibliothek (`backup::Reason` neu: `BeforeSync`, Dateianlass `vor-sync`), `integrity_check` des
    Schnappschusses, ersetzt `weile.db` (Temporärdatei + Umbenennen), übernimmt die mitgelieferten
    Anhänge. `pub struct JoinReport { pub backup_file: String, pub previous_documents: usize }`.
  - Sicherungen: Dateiname `weile-<zeit>-<anlass>-<dev8>.db`, `<dev8>` = erste 8 Zeichen der
    `deviceId` ohne Bindestriche; `parse_name` liest beide Formen. `prune` im zweiten
    Sicherungsort räumt nur Dateien mit eigenem `<dev8>` (und alte ohne Kürzel) auf.
  - `restore_backup` ruft danach `leave_sync`.

- [ ] **Step 1: Write the failing tests:** `peer_roundtrip_and_lookup_by_fingerprint`,
  `snapshot_drops_peers_and_device_settings` (Einstellung `backupDir` gesetzt → im Schnappschuss
  fehlt sie; `sync_peers` leer; Prüfwert-Wurzel gleich dem Original),
  `join_replaces_library_with_backup_first` (B hat 3 Notizen → `JoinReport.previous_documents ==
  3`, Sicherung existiert und enthält sie, danach hat B den Stand von A und eigene Gerätekennung),
  `backup_names_carry_device_and_prune_only_own` (zwei Geräte im selben Ordner, je 10
  Sicherungen → `prune` von A löscht keine von B), `restore_leaves_sync`.
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement.** **Step 4: Run** → PASS.
- [ ] **Step 5: Commit** „Sync: Gegenstellen, Schnappschuss zum Beitreten, Sicherungen pro Gerät“.

### Task 7: Crate `weile-sync`, Identität und TLS mit festgenagelten Schlüsseln

**Files:**
- Create: `crates/weile-sync/Cargo.toml`, `crates/weile-sync/src/lib.rs`,
  `crates/weile-sync/src/identity.rs`, `crates/weile-sync/src/tls.rs`
- Modify: `Cargo.toml` (Workspace-Mitglied)
- Test: `crates/weile-sync/tests/tls.rs`

**Interfaces:**
- Produces:
  - `pub struct Identity` mit `pub fn generate() -> Result<Identity>` (Ed25519 über rcgen,
    selbst signiert, Common Name `weile-sync`), `pub fn from_pkcs8(der: &[u8]) -> Result<Identity>`,
    `pub fn to_pkcs8(&self) -> Vec<u8>`, `pub fn fingerprint(&self) -> String`.
  - `pub fn fingerprint_of(cert_der: &[u8]) -> Result<String>` (SPKI aus dem Zertifikat).
  - `pub(crate) enum PeerCheck { Pinned(Arc<dyn Fn(&str) -> bool + Send + Sync>), Pairing }`;
    `pub(crate) fn server_config(id: &Identity, check: PeerCheck) -> Arc<rustls::ServerConfig>`,
    `pub(crate) fn client_config(id: &Identity, check: PeerCheck) -> Arc<rustls::ClientConfig>`:
    nur TLS 1.3, Client-Zertifikat Pflicht, eigener Verifier: Signatur des Handshakes prüfen
    (`rustls::crypto::verify_tls13_signature` mit dem Provider), dann Fingerabdruck gegen
    `Pinned`; bei `Pairing` jeden gültig signierten Schlüssel annehmen und den Fingerabdruck
    für Aufgabe 9 merken. Kein Prüfen von Namen oder Gültigkeitsdauer.
  - `pub type Result<T> = std::result::Result<T, SyncError>`; `#[derive(Debug, thiserror::Error)]
    pub enum SyncError { Io, Tls, Protocol(String), Rejected(String), Paused(String),
    Core(weile_core::Error) }`.

- [ ] **Step 1: Write the failing tests:** `identity_roundtrip_keeps_fingerprint`,
  `pinned_peers_connect` (zwei Identitäten, je gegenseitig festgenagelt, TLS über `127.0.0.1:0`
  → Verbindung steht, beide sehen den Fingerabdruck der anderen),
  `unknown_client_rejected_before_data` (Server nagelt nur X fest, Client Y → Handshake scheitert,
  Server hat kein Byte Anwendungsdaten gelesen), `unknown_server_rejected`,
  `tls12_refused` (Client nur TLS 1.2 → scheitert).
- [ ] **Step 2: Run** `cargo test -p weile-sync --test tls` → FAIL.
- [ ] **Step 3: Implement.** **Step 4: Run** → PASS.
- [ ] **Step 5: Commit** „Sync: Gerätschlüssel und TLS mit festgenagelten Schlüsseln“.

### Task 8: Rahmen, Nachrichten, Begrüßung, Versionsprüfung

**Files:**
- Create: `crates/weile-sync/src/frame.rs`, `crates/weile-sync/src/msg.rs`,
  `crates/weile-sync/src/hello.rs`
- Test: `crates/weile-sync/tests/hello.rs`

**Interfaces:**
- Produces:
  - `pub(crate) async fn write_msg<W: AsyncWrite + Unpin>(w: &mut W, m: &Msg) -> Result<()>`,
    `pub(crate) async fn read_msg<R: AsyncRead + Unpin>(r: &mut R) -> Result<Msg>` (Grenzen aus den
    Global Constraints; Länge über der Grenze → `Protocol`, Verbindung zu).
  - `#[derive(Serialize, Deserialize)] #[serde(tag = "t", rename_all = "snake_case")] pub(crate)
    enum Msg { Hello(Hello), Package(ChangePackage), Ack { covers: BTreeMap<String, i64> },
    Want { objects: Vec<SyncObject> }, Objects(ChangePackage), DigestReq { bucket: Option<u8> },
    DigestRoot(SyncDigest), DigestObjects { bucket: u8, objects: BTreeMap<String, String> },
    AttReq { hash: String, offset: u64 }, AttChunk { hash: String, offset: u64, total: u64,
    data: String /* base64 */ }, AttMissing { hash: String }, SnapshotReq, SnapshotChunk { offset:
    u64, total: u64, data: String }, Pair(PairMsg), Bye, Error { code: String, message: String } }`.
  - `pub(crate) struct Hello { protocol: u32, schema_version: i64, app_version: String, library_id:
    Option<String>, device_id: String, name: String, wall_ms: i64, vector: BTreeMap<String, i64> }`.
  - `pub(crate) enum HelloOutcome { Ok { clock_skew_ms: i64 }, Paused(String) }` aus
    `pub(crate) fn check_hello(own: &Hello, peer: &Hello) -> HelloOutcome`: Protokoll- oder
    Schema-Version verschieden → `Paused` mit Text „Sync pausiert: <name> hat Weile <app_version>,
    dieses Gerät <app_version>. Bitte aktualisieren.“ (über `tr!`); verschiedene `library_id`
    (beide gesetzt) → `Rejected`.

- [ ] **Step 1: Write the failing tests** (Unit-Tests in `frame.rs`/`hello.rs` über
  `tokio::io::duplex`): `frame_roundtrip`, `oversized_frame_closes` (Länge 16 MiB + 1 → Err ohne
  den Rumpf zu lesen), `schema_mismatch_pauses` (`check_hello` → `Paused`, Text nennt beide
  `app_version`), `library_mismatch_rejected`, `clock_skew_reported` (wall_ms 6 min auseinander →
  `clock_skew_ms` ≥ 300_000). Der Netztest dazu steht in Aufgabe 10.
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement.** **Step 4: Run** → PASS.
- [ ] **Step 5: Commit** „Sync: Rahmen, Nachrichten und Begrüßung“.

### Task 9: Kopplung mit Code-Vergleich und Festlegung

**Files:**
- Create: `crates/weile-sync/src/pairing.rs`
- Test: `crates/weile-sync/tests/pairing.rs`

**Interfaces:**
- Consumes: `tls::PeerCheck::Pairing`, `Store::add_sync_peer`.
- Produces:
  - `pub(crate) enum PairMsg { Commit { c: String }, NonceA { n: String }, RevealB { n: String },
    Confirm { ok: bool } }` (hex, Zufall 32 Byte aus `getrandom`).
  - Ablauf, B verbindet sich mit A (B = Initiator), beide im Modus `Pairing`:
    1. B: `Commit { c = hex(SHA-256("weile-pair-commit" ‖ nB)) }`
    2. A: `NonceA { nA }`
    3. B: `RevealB { nB }`; A prüft `c`, sonst Abbruch `Rejected`.
    4. Beide: `code = u32::from_be_bytes(SHA-256("weile-pair-code" ‖ X ‖ fpA ‖ fpB ‖ nA ‖ nB)[0..4])
       % 1_000_000`, sechsstellig mit Nullen; `X` = 32 Byte TLS-Exporter
       (`export_keying_material`, Label `b"EXPORTER-weile-pairing"`, kein Kontext); `fpA`, `fpB`
       als ASCII-hex.
    5. Beide Seiten zeigen den Code; `Confirm { ok }` in beide Richtungen; nur wenn beide `true`:
       beide tragen die andere Seite in `sync_peers` ein (`paired_at = now`).
  - `pub struct PairingRequest { pub code: String, pub peer_name: String, pub peer_fingerprint:
    String, confirm: oneshot::Sender<bool> }` mit `pub fn confirm(self, ok: bool)`.
    `pub(crate) async fn pair_as_initiator(stream: TlsStream, own: &Hello, store: &Arc<Mutex<Store>>,
    requests: &mpsc::Sender<PairingRequest>, now: i64) -> Result<SyncPeer>` und
    `pair_as_responder` (gleiche Parameter). Zeitlimit 120 s ohne Bestätigung → Abbruch.

- [ ] **Step 1: Write the failing tests** (Unit-Tests in `pairing.rs`, zwei Stores, TLS über
  `127.0.0.1:0` im Modus `Pairing`, Bestätigung im Test über den `mpsc::Receiver`): `both_sides_show_same_code_and_pair`
  (Codes gleich, nach beidseitigem `confirm(true)` stehen beide in `sync_peers`),
  `one_side_declines_nobody_pairs`, `wrong_reveal_aborts` (manipulierter Initiator schickt anderes
  `nB` → A bricht ab, nichts eingetragen), `relay_in_the_middle_shows_different_codes`
  (Testknoten M beendet TLS zu A und zu B und reicht die Kopplungsnachrichten weiter, mit festen
  Zufallswerten → Code auf A ≠ Code auf B), `pairing_times_out`.
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement.** **Step 4: Run** → PASS.
- [ ] **Step 5: Commit** „Sync: Kopplung mit Code-Vergleich und Festlegung“.

### Task 10: Sitzung – Abgleich, Bestätigung, Wiederaufnahme, laufendes Nachschieben

**Files:**
- Create: `crates/weile-sync/src/session.rs`, `crates/weile-sync/src/node.rs`
- Modify: `crates/weile-sync/src/lib.rs`
- Test: `crates/weile-sync/tests/session.rs`

**Interfaces:**
- Consumes: `export_changes`, `import_changes`, `version_vector`, `wanted_objects`,
  `export_objects`, `mark_unservable`, `sync_peers`/`update_sync_peer`, Aufgabe 8 und 9.
- Produces (Knoten-Grundgerüst; Aufgabe 13 ergänzt Status und Wiederverbinden):
  - `pub struct Config { pub store: Arc<Mutex<Store>>, pub identity: Identity, pub device_name:
    String, pub app_version: String, pub listen: SocketAddr, pub poll_ms: u64, pub db_dir: PathBuf,
    pub backups_dir: PathBuf }` (`poll_ms` Vorgabe 250).
  - `pub async fn start(config: Config) -> Result<Running>`; `Running { pub addr: SocketAddr, … }`
    mit `stop(self)`, `notify_changed(&self)`, `connect(&self, device_id: &str, address:
    SocketAddr)`, `pair(&self, address: SocketAddr) -> Result<()>`,
    `pairing_requests(&self) -> mpsc::Receiver<PairingRequest>` (einmal abholbar).
  - Sitzung: Nach der Begrüßung schickt jede Seite in Paketen zu höchstens 500 Einträgen, was der
  anderen laut deren `vector` fehlt; der Empfänger spielt jedes Paket ein und antwortet mit
  `Ack { covers }`; der Sender setzt `acked` erst nach dem `Ack` (Abbruch vor dem `Ack` = Paket
  wird beim nächsten Mal neu geschickt; Einspielen ist idempotent). Danach: `Want`/`Objects` für
  `wanted_objects`; liefert keine Gegenstelle etwas Neues → `mark_unservable`. Danach bleibt die
  Verbindung offen: Der Knoten prüft den eigenen Versionsvektor alle 250 ms
  (`Config::poll_ms`) und auf `Running::notify_changed()` sofort, und schiebt Neues nach.
  `last_sync` wird gesetzt, wenn beide Seiten einander alles bestätigt haben. Weiterleitung ergibt
  sich aus den Versionsvektoren (alles, was A von C hat, geht an B).

- [ ] **Step 1: Write the failing tests** (Hilfe: `node(dir, name) -> (Arc<Mutex<Store>>,
  Running)`, zwei bzw. drei gekoppelte Knoten über Aufgabe 9 mit automatischer Bestätigung):
  `initial_sync_converges` (je 20 Notizen offline auf A und B → nach Verbinden gleiche Wurzel),
  `live_edit_arrives_within_two_seconds`, `three_nodes_forward_via_middle` (A–B–C, A und C nicht
  verbunden, Bearbeitung auf A in ≤ 2 s auf C), `drop_mid_package_resumes`
  (Testhaken bricht die Verbindung nach dem dritten Paket ab, Wiederverbinden → gleiche Wurzel,
  `sync_invariant_violations` leer, keine Version doppelt), `paused_peer_collects_and_sends_after_update`
  (Knoten mit künstlich verschiedener `schema_version` → kein `import_changes` auf beiden Seiten;
  nach Neustart mit gleicher Version gehen die gesammelten Änderungen raus),
  `unservable_want_not_repeated_over_network`.
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement.** **Step 4: Run** → PASS.
- [ ] **Step 5: Commit** „Sync: Sitzung mit Bestätigung, Wiederaufnahme und Nachschieben“.

### Task 11: Beitreten per Schnappschuss, Anhänge übertragen

**Files:**
- Create: `crates/weile-sync/src/join.rs`, `crates/weile-sync/src/attachments.rs`
- Test: `crates/weile-sync/tests/join.rs`, `crates/weile-sync/tests/attachments.rs`

**Interfaces:**
- Consumes: `Store::sync_snapshot`, `library::join_from_snapshot`, `Store::missing_attachments`,
  `Store::store_attachment_file`, `Store::attachment_path`.
- Produces:
  - `pub async fn join(config: &Config, address: SocketAddr, reset_settings: &[&str]) ->
    Result<JoinOutcome>`: Kopplung (Aufgabe 9) mit einem Gerät ohne gemeinsame `library_id`, dann
    `SnapshotReq`; A schickt den Schnappschuss in 1-MiB-Stücken, B sammelt in
    `<db_dir>/weile.db.sync-part`, ruft `join_from_snapshot` und holt danach die Anhänge.
    `pub struct JoinOutcome { pub report: JoinReport, pub peer: SyncPeer }`. Die App öffnet die
    Bibliothek danach neu (3b); der Test öffnet sie selbst.
  - Anhänge: Nach jedem Einspielen und beim Verbinden fordert der Knoten
    `missing_attachments` mit `AttReq { hash, offset }` an; Stücke landen in
    `attachments/.part/<hash>`; `offset` = vorhandene Länge (Wiederaufnahme); nach dem letzten
    Stück `store_attachment_file` (Hash-Prüfung). Hash falsch → Teildatei löschen, neu anfordern
    (höchstens 3-mal je Verbindung, dann `last_error`). Gegenstelle ohne Datei → `AttMissing`,
    bei einem anderen Gerät versuchen.

- [ ] **Step 1: Write the failing tests:** `join_takes_over_library` (A mit 50 Notizen, 3
  Anhängen, 2 Personen; B mit eigenen 3 Notizen → nach `join` gleiche Wurzel, B-Notizen nur in der
  Sicherung, Anhänge vorhanden), `join_refused_when_declined`,
  `large_attachment_chunked_and_resumed` (5 MiB, Abbruch nach 2 Stücken → danach vollständig,
  Hash stimmt), `corrupted_chunk_is_rerequested` (Testhaken verfälscht ein Stück → Datei erscheint
  erst nach erneutem Anfordern, nie mit falschem Inhalt), `attachment_from_third_device`.
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement.** **Step 4: Run** → PASS.
- [ ] **Step 5: Commit** „Sync: Beitreten per Schnappschuss und Anhänge übertragen“.

### Task 12: Prüfung und Reparatur (12)

**Files:**
- Create: `crates/weile-sync/src/check.rs`
- Modify: `crates/weile-core/src/sync/digest.rs` (Objekte zu Schlüsseln für die Reparatur)
- Test: `crates/weile-sync/tests/check.rs`

**Interfaces:**
- Produces:
  - `pub fn Store::objects_for_keys(&self, keys: &[String]) -> Result<ChangePackage>` in
    `weile-core`: alle Datensätze der Objekte mit diesen Prüfwert-Schlüsseln (Dokumente,
    Personen, Löschdatensätze, Mengen, Kalender), `covers` leer.
  - `#[derive(Debug, Clone, PartialEq, Serialize)] pub struct CheckReport { pub equal: bool, pub
    documents: usize, pub people: usize, pub attachments: usize, pub repaired: usize, pub
    differing: Vec<String>, pub checked_at: i64 }`.
  - `Running::check_now(device_id) -> Result<CheckReport>`: beide Seiten `PRAGMA
    integrity_check` (Fehler → kein Abgleich, `last_error`), Wurzel vergleichen; verschieden →
    Fächer → Objektschlüssel; für abweichende Schlüssel `objects_for_keys` in beide Richtungen
    einspielen (Stufe 1), fehlende Anhänge neu anfordern; erneut vergleichen (Stufe 2);
    `differing` = was danach noch abweicht. Automatisch: Wurzel nach jedem vollständigen Abgleich,
    gründlich einmal je 24 h (Zeitpunkt in `sync_peers`), nicht während Anhänge fehlen.
  - `Running::resync_all(device_id) -> Result<CheckReport>`: alle Datensätze beider Seiten
    (`export_changes` mit leerem Vektor ohne Grenze) in beide Richtungen, dann `check_now`.
  - Diagnose: `CheckReport` und die abweichenden Objekt-Prüfwerte als JSON ohne Inhalt
    (`pub fn diagnostic_json(&self) -> String`).

- [ ] **Step 1: Write the failing tests:** `equal_libraries_check_with_one_value` (nur
  `DigestRoot` ausgetauscht, über einen Nachrichtenzähler geprüft), `lost_version_repaired`
  (auf B per SQL eine Version samt Protokolleintrag gelöscht → `check_now` → `repaired ≥ 1`,
  `equal`), `missing_attachment_file_repaired`, `corrupt_database_refuses_sync`
  (beschädigte Kopie → Err, nichts übertragen), `resync_all_converges`.
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement.** **Step 4: Run** → PASS.
- [ ] **Step 5: Commit** „Sync: Prüfung mit Reparatur und vollständiger Neuabgleich“.

### Task 13: Knoten-API, Status, Wiederverbinden

**Files:**
- Modify: `crates/weile-sync/src/node.rs`, `crates/weile-sync/src/lib.rs`
- Test: `crates/weile-sync/tests/node.rs`

**Interfaces:**
- Consumes: `Config`, `start`, `Running` aus Aufgabe 10.
- Produces:
  - `Running` zusätzlich: `status(&self) -> Vec<PeerStatus>`, `remove_peer(&self, device_id: &str)
    -> Result<()>`.
  - `#[derive(Debug, Clone, PartialEq, Serialize)] pub struct PeerStatus { pub device_id: String,
    pub name: String, pub connected: bool, pub last_sync: Option<i64>, pub last_seen: Option<i64>,
    pub paused: Option<String>, pub last_error: String, pub clock_skew_ms: Option<i64>,
    pub open_conflicts: usize, pub open_questions: usize, pub rejected_attempts: u32 }`.
  - Verbindet sich mit jeder gekoppelten Gegenstelle mit bekannter `address` und hält die
    Verbindung; nach Abbruch neuer Versuch mit Wartezeit 1, 2, 4 … höchstens 60 s. Abgewiesene
    fremde Verbindungen zählen `rejected_attempts` (nur Zahl, keine Meldung je Versuch).
    `remove_peer` trennt, löscht die Gegenstelle; ihr Schlüssel wird danach abgewiesen.

- [ ] **Step 1: Write the failing tests:** `status_reflects_connection_and_sync`,
  `reconnects_after_restart_of_peer`, `removed_peer_is_rejected` (danach Handshake scheitert,
  `rejected_attempts` steigt), `stranger_attempts_counted_not_served`,
  `stop_closes_port` (nach `stop` lässt sich der Port neu binden).
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement.** **Step 4: Run** → PASS.
- [ ] **Step 5: Commit** „Sync: Knoten mit Status und Wiederverbinden“.

### Task 14: Dokumentation und Plan für 3b

**Files:**
- Modify: `docs/ARCHITECTURE.md` (neuer Abschnitt 6.21b Netz; §5 Schema 18), `docs/OPEN_ITEMS.md`
  (2k aktualisieren, neuer Abschnitt 2l), `CHANGELOG.md` (Unreleased: Schema 18, noch keine
  sichtbare Änderung), `docs/SECURITY.md` (Abschnitt Sync: TLS 1.3, festgenagelte Schlüssel,
  Kopplung mit Festlegung, kein Lauschen ohne Start), Spec (Abweichungen 1–6 einarbeiten), dieser
  Plan (Abschnitt „Nachträge aus der Umsetzung“ für 3b und 4).

- [ ] **Step 1: Write** die Änderungen. In die Nachträge für 3b mindestens: privater Schlüssel in
  den Schlüsselbund (`keyring` ist in `src-tauri` vorhanden), mDNS `_weile-sync._tcp` mit
  `libraryId`-Hash und `deviceId` im TXT-Eintrag, Port-Einstellung (eigener Vorgabewert für
  TEST/DEV), Seite „Sync“, Status in der Kopfzeile, Text für macOS „Lokales Netzwerk“ und
  Windows-Firewall, Neuöffnen der Bibliothek nach `join`, Warnung vor `restore_backup` im Verbund,
  `notify_changed` nach jedem Speichern. Für Etappe 4: Reparatur Stufe 3 aus Spec 12 („Stand von
  <Gerät> übernehmen“ für Objekte, die nach `check_now` in `differing` bleiben) samt Oberfläche.
- [ ] **Step 2: Run** alle Prüfungen aus den Global Constraints → grün.
- [ ] **Step 3: Commit** „Sync Etappe 3a: Dokumentation“.

## Nachträge aus der Umsetzung (für die Pläne von Etappe 3b und 4)

### Abweichungen vom Plan (umgesetzt, in der Spec unter „Abweichungen in Etappe 3a“)

- Migration `0018_sync_net.sql` wurde von späteren Aufgaben an Ort und Stelle erweitert (nie
  ausgeliefert, Schema bleibt 18): zusätzlich `sync_unservable`, `sync_removals`,
  `sync_peers.last_check`, Protokoll-Art `device_removal`. Protokoll-Arten danach also elf, nicht
  zehn.
- Ausführungsreihenfolge 1, 2, 3, 4, 6, 5, 7 … 14 (`gc_attachments_synced` braucht `sync_peers`).
- Neue Abhängigkeit `rustls-webpki` (nur Zerlegen des Zertifikats für den Fingerabdruck, derselbe
  Parser wie in rustls); `serde_json` mit Feature `float_roundtrip` im Workspace (kanonisches JSON
  wird dadurch überall idempotent).
- `join(config, config_dir, address, requests: &mpsc::Sender<PairingRequest>)` ohne Parameter
  `reset_settings` (`config_dir` aus der Abschlussrunde: `join` koppelt unter einer neuen
  Geräte-ID und schreibt sie vor dem Ersetzen in `device.json`, U6);
  `Hello` hat ein Feld `joining`. Die Geräteeinstellungen streicht A über
  `library::DEVICE_SETTINGS`. `join_from_snapshot` bekommt die Geräte-ID des Beitretenden.
- Ein Port für Kopplung und Sitzung mit 1-Byte-Vorspann (`S`/`P`); Gegenstelle aus dem
  TLS-Fingerabdruck, `Hello.device_id` muss passen; eine Sitzung je Gegenstelle.
- Sicherung „vor Sync“ (`BackupReason::BeforeSync`) heißt mit den letzten 8 Hex-Zeichen der
  Geräte-ID; Frontend-Beschriftung „vor Sync“ / „before sync“ (`src/api/generated.ts` von Hand,
  `BackupSettings.tsx`, `en.ts`).
- Entfernen eines Geräts gilt im ganzen Verbund (U2); **U4: endgültig je Fingerabdruck**, Wieder-
  einstieg nur mit neuem Schlüssel („neu koppeln“). Umgesetzt in der Abschlussrunde
  (`removed` immer 1, Kopplung eines entfernten Schlüssels wird in beiden Rollen abgewiesen).
- Prüfung: kurzer Wurzelvergleich beim Verbinden und nach 30 s Ruhe statt nach jedem Abgleich
  (U5, umgesetzt in der Abschlussrunde); `check_now` mit 60 s Zeitgrenze, pausiert bei
  Anhang-Fortschritt (U1);
  `import_repair` hebt `sync_seq` nie an.
- Wiederherstellen einer Sicherung und Beitreten vergeben eine neue Geräte-ID (U6,
  `restore_backup(…, config_dir, …)`); eine Sitzung mit einer Gegenstelle, die mehr von der
  eigenen ID kennt, pausiert („neu beitreten“).
- Anhangdateien endgültig gelöschter Notizen räumt der Knoten auf, sobald alle gekoppelten
  Geräte den aktuellen Stand bestätigt haben (U7; `Ack { covers, vector }`).
- `src-tauri` ist nicht ganz unverändert (nicht im Container baubar, lokal prüfen):
  `calendar.rs` (3 Aufrufe mit `now`), `second_backup.rs` (Geräte-ID, `paths()` als 4-Tupel),
  `library.rs` (`config_dir()`), `backups.rs` (`restore_backup` mit `config_dir`).

### Für Etappe 3b (Oberfläche, mDNS, Betriebssystem)

- **Privater Schlüssel in den Schlüsselbund** (`keyring` ist in `src-tauri` vorhanden); `Identity`
  speichert nur den PKCS#8-Schlüssel (`to_pkcs8`/`from_pkcs8`), das Zertifikat wird beim Laden neu
  ausgestellt.
- **mDNS** `_weile-sync._tcp` mit `libraryId`-Hash und `deviceId` im TXT-Eintrag (keine Klartext-
  Namen); dazu manuelle Eingabe „Adresse:Port“. Entfernte Geräte versuchen weiter zu verbinden;
  die annehmende Seite verbindet nach einer Neu-Kopplung nicht von selbst → mit mDNS lösen.
- **Port-Einstellung** mit eigenem Vorgabewert für TEST/DEV (`Config.listen`); gelauscht wird nur
  nach `weile_sync::start`.
- **Seite „Sync“** in den Einstellungen, **Status in der Kopfzeile** (`Running::status()`,
  `PeerStatus`); dort auch Uhrenabweichung (`clock_skew_ms`, Hinweis ab 5 min) und abgewiesene
  Verbindungsversuche (`rejected_attempts`) anzeigen.
- **Texte für macOS „Lokales Netzwerk“ und Windows-Firewall**, Erkennen, wenn kein Gerät gefunden
  wird (Spec 7).
- **Neuöffnen der Bibliothek nach `join`**: `join` tauscht den `Store` im gemeinsamen
  `Arc<Mutex<Store>>` aus; die App muss trotzdem andere Verbindungen darauf (z. B. den MCP-Server)
  vorher schließen bzw. danach neu aufbauen. Beim Beitritt `discard_empty_documents` und die
  Schreibsperre beachten.
- **Fehlgeschlagener Beitritt** lässt die Kopplung auf beiden Seiten bestehen (Bibliotheken
  verschieden, Sitzungen werden abgewiesen) → Oberfläche muss das anzeigen und aufräumen
  (Gerät entfernen oder erneut beitreten).
- **Beitrittswarnung** (Spec 9) um den Hinweis ergänzen: Die Sicherung „vor Sync“ liegt nur lokal
  und wird nach 30 Tagen aufgeräumt.
- **Warnung vor `restore_backup` im Verbund**: Das Gerät verlässt den Verbund (`leave_sync`, leert
  `sync_peers` und `sync_unservable`); danach Beitreten oder allein weiterarbeiten.
- **`notify_changed` nach jedem Speichern** aufrufen (sonst greift erst der Abfragetakt von
  250 ms).
- **Test aus Spec 5:** Jeder Einstellungsschlüssel muss als geteilt oder gerätelokal
  (`library::DEVICE_SETTINGS`) eingestuft sein.
- **Kopplungs-Ablehnung** (Gerät schon gekoppelt, „erst entfernen“): Text in beiden Sprachen
  prüfen; **Bidi-Steuerzeichen** aus Gerätenamen der Gegenstelle entfernen (Namen sind auf 64
  Zeichen begrenzt, sonst ungeprüft).
- **„Neu koppeln“** (U4): Oberfläche zum Erzeugen eines neuen Schlüssels für ein entferntes Gerät.
- **Nach dem Wiederherstellen** (U6) auch den Schlüssel neu erzeugen; der alte Geräteeintrag
  bleibt auf den anderen Geräten, bis er entfernt wird. Sicherungen mit der alten Geräte-ID im
  Namen räumt `prune_matching` nicht mehr auf.
- **M4:** `store_attachment_file` prüft den Hash großer Anhänge unter der Store-Sperre; Hash
  ohne Sperre berechnen, unter der Sperre nur prüfen und umbenennen. `VACUUM INTO` für den
  Schnappschuss ebenso (zweite, nur lesende Verbindung).
- **M6:** Die Kopplungs-Begrüßung schickt `library_id` im Klartext an jeden, der eine Kopplung
  beginnt; stattdessen einen gesalzenen Hash (Exporter als Salz) vergleichen.
- **M7:** `Running::status()` / `remove_peer()` sperren den Store auf dem aufrufenden Thread;
  aus asynchronem Code blockiert das einen Laufzeit-Thread → dokumentieren oder asynchrone
  Varianten anbieten.
- **M8:** `epochs` bekommt nach `forget_peer` ggf. einen neuen Eintrag, `forgotten` wächst
  unbegrenzt (harmlos) → aufräumen.
- **M9:** `.snapshot-*.tmp` (Seite A) und `attachments/.part/*` nach einem Absturz beim `start`
  wegräumen; `.part`-Dateien landen derzeit auch in Sicherungen.
- **Lokal zu bauen** (im Container nicht möglich): `src-tauri` mit den Änderungen aus
  `calendar.rs` und `second_backup.rs`, `src/api/generated.ts` (von Hand geändert, mit dem
  Bindings-Test prüfen).

### Für Etappe 4 (Konflikte, Reparatur)

- **Reparatur Stufe 3** aus Spec 12: „Stand von <Gerät> übernehmen“ für Objekte, die nach
  `check_now` in `CheckReport.differing` bleiben, samt Oberfläche und Diagnose-Export
  (`CheckReport::diagnostic_json`).
- Übrige Punkte aus Etappe 2 (Konflikt-Oberfläche, Platzhalter für leere Löschabfrage-Titel) siehe
  `docs/OPEN_ITEMS.md` 2k und 2l.
