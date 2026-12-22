# Sync Etappe 3b (App-Anbindung) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Zwei echte Weile-Installationen (Windows, macOS) im selben Netz finden sich, werden mit
Code gekoppelt, eine tritt der Bibliothek der anderen bei, und danach gleichen sie sich
selbständig ab, mit Status, Prüfung, Pause und Verlassen in der Oberfläche.

**Architecture:** `weile-sync` bekommt die Lücken geschlossen, die erst im echten Netz auffallen
(tote Verbindungen, mehrere Adressen, Kopplung nur auf Wunsch, Ereignisse, mDNS). In `src-tauri`
kapselt ein Tauri-freier `Manager` Knoten, Schlüssel und Abläufe und ist damit ohne Fenster
testbar; dünne Befehle reichen ihn an die Oberfläche. Die Oberfläche ist eine Ansicht „Sync“ und
ein Zeichen in der Kopfzeile.

**Tech Stack:** Rust (tokio, `weile-sync`, `mdns-sd` 0.23, `keyring` 3.6), Tauri 2, React/TypeScript, Vitest.

**Spec:** `docs/superpowers/specs/2026-12-21-sync-design.md` (Abschnitte 5, 7, 8, 9, 11, 12);
dazu „Nachträge aus der Umsetzung“ in `docs/superpowers/plans/2026-12-21-sync-etappe-3a-netzkern.md`
und `docs/OPEN_ITEMS.md` 2l.

## Entscheidungen des Nutzers für 3b (21.12.2026)

- **V1:** Der Schutz offener Notizen (Spec 6) bleibt in Etappe 4. Bis dahin löscht oder
  überschreibt eine offene Notiz beim nächsten Tippen, was inzwischen vom anderen Gerät kam
  (`save_document` behandelt jeden fehlenden Block als gelöscht); nur die Historie behält es.
  3b ist deshalb eine Testversion.
- **V2:** „Pause“ und „Verbund verlassen …“ sind getrennt. Pause: kein Lauschen, kein Abgleich, die
  Kopplung bleibt. Verlassen: endgültig, mit Rückfrage.

- **V3 (22.12.2026, nach Messung):** Prüfungen (Wurzelvergleich, gründlich, von Hand) laufen im
  Hintergrund über eine eigene Leseverbindung, ohne die Bibliothek zu sperren; kein Merken von
  Prüfwerten.

## Abweichungen von der Spec (vom Nutzer am 21.12.2026 bestätigt)

1. **Nur in DEV und TEST sichtbar** (folgt aus V1). In PROD gibt es weder Ansicht noch Befehle mit
   Wirkung, es wird nie gelauscht. Etappe 4 hebt das auf.
2. **Kopplung nur nach „Gerät hinzufügen“.** Das annehmende Gerät nimmt Kopplungen nur an, wenn der
   Nutzer dort diesen Knopf gedrückt hat, 5 Minuten lang. Sonst könnte jeder im Netz (Hotel-WLAN)
   Kopplungsfragen auf den Bildschirm bringen.
3. **Die Warnung „Bibliothek wird ersetzt“ kommt vor dem Codevergleich,** nicht danach: `join`
   lädt und ersetzt direkt nach der Kopplung.
4. **Zwei Wege zum Verbinden:** *Beitreten* (Bibliothek wird ersetzt) und *Wieder verbinden* (gleiche
   Bibliothek, z. B. nach Wiederherstellen einer Sicherung: es wird zusammengeführt, nichts ersetzt).
   Weile erkennt an der Bibliothekskennung, welcher Weg passt.
5. **Lebenszeichen:** Der Netzkern erkennt bisher keine tote Verbindung (Laptop zugeklappt, WLAN
   gewechselt); sie gälte dauerhaft als verbunden und könnte das Wiederverbinden verhindern.
6. **Verlassen meldet sich ab:** neue Nachricht `Leave`; das andere Gerät entfernt das gehende sofort.
   Ist keines erreichbar, sagt die Oberfläche, dass man es dort von Hand entfernen muss.
7. **„Wird von <Gerät> geladen …“ im Anhang-Block (4.8)** folgt in Etappe 4 mit der übrigen
   Editor-Arbeit. Bis dahin zeigt der Block den vorhandenen Fehlerzustand; nach dem Eintreffen
   erscheint die Datei beim nächsten Öffnen.
8. **Konflikte und Löschabfragen** zeigt 3b nur als Zahl, ohne Auflösung (Etappe 4, wie geplant).
   Kalender-Abos kommen schon mit (3a), Mail-Regel und geteilte Einstellungen in Etappe 5.

## Global Constraints

- Branch `claude/eloquent-curie-suhxs3`, nur dorthin pushen, kein Pull Request.
- Commits auf Deutsch, Ende exakt:
  `Co-Authored-By: Claude Opus 5.6 <noreply@anthropic.com>` und
  `Claude-Session: https://claude.ai/code/session_01Ru8SfBwjEUEfNiX5F1V75z`.
- Kommentare Deutsch. Texte: Rust über `tr!("deutsch", "english")`; Oberfläche über `t('deutsch')`
  mit Eintrag in `src/i18n/en.ts`. `docs/UI.md`, `ARCHITECTURE.md`, `OPEN_ITEMS.md`, `CHANGELOG.md`
  englisch.
- Schema bleibt **18**, Protokoll bleibt **1** (beides nie ausgeliefert, darf noch geändert werden).
- Neue Abhängigkeit nur `mdns-sd = { version = "0.23", default-features = false, features = ["async"] }`
  in `crates/weile-sync`, dazu `weile-sync` und `tokio` in `src-tauri`.
- Ports: PROD **47331**, TEST **47332**, DEV **47333** (Agent belegt 47321–47323). Gelauscht wird auf
  `0.0.0.0`, und nur bei eingeschaltetem, nicht pausiertem Sync.
- Der private Schlüssel liegt nur im Schlüsselbund: nie in Datenbank, Datei, Sicherung, Protokoll
  oder Fehlertext.
- Netztests binden nur `127.0.0.1:0` und benutzen kein mDNS (Multicast fehlt in CI-Umgebungen).
- `src-tauri` ist im Container baubar nach
  `apt-get install -y libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev`
  und `mkdir -p dist`.
- Jede Aufgabe endet grün mit `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`,
  `cargo fmt --all --check`, `npm run typecheck`, `npx vitest run`.
- Nach Änderung an Rust-Typen der Oberfläche:
  `WEILE_UPDATE_BINDINGS=1 cargo test -p weile-app bindings`. `generated.ts` nie von Hand ändern.

## Review Focus

1. **Laptop zugeklappt oder WLAN gewechselt** → nach höchstens 30 s „nicht erreichbar“, beim
   Wiederkommen neue Sitzung ohne Neustart → Aufgabe 1.
2. **Rechner mit mehreren Netzkarten** (Docker, VPN, WSL) → die erreichbare Adresse gewinnt, nicht die
   erste → Aufgabe 3.
3. **Bibliothek wechseln, verschieben, wiederherstellen während Sync läuft** → der Knoten steht vorher
   still und läuft danach auf der richtigen Bibliothek → Aufgabe 7.
4. **Schlüsselbund gesperrt oder nicht vorhanden** → klare Meldung, kein neuer Schlüssel über den
   alten, die App läuft normal weiter → Aufgabe 6.
5. **Port belegt** (zweite Weile, anderes Programm) → Meldung mit Portnummer, App läuft weiter →
   Aufgabe 6.

---

### Task 1: Tote Verbindungen erkennen

**Files:**
- Modify: `crates/weile-sync/src/msg.rs`, `session.rs`, `node.rs` (`TestHooks`)
- Test: `crates/weile-sync/tests/liveness.rs`

**Interfaces:**
- Produces: `Msg::Ping`, `Msg::Pong` (ohne Felder); `session::PING_EVERY = 10 s`,
  `session::DEAD_AFTER = 30 s`; `TestHooks { ping_ms: Option<u64>, dead_ms: Option<u64>, .. }`.

Vorgaben: Als Lebenszeichen zählt **jedes empfangene Byte**, nicht erst ein ganzer Rahmen (ein
16-MiB-Rahmen über langsames WLAN dauert länger als ein Ping). `Ping` geht raus, wenn `PING_EVERY`
lang nichts ankam. `Pong` antwortet die Leseaufgabe selbst, nicht die Sitzungsschleife: Ein langes
Einspielen darf die Gegenstelle nicht für tot erklären. Nach `DEAD_AFTER` ohne Byte endet die Sitzung
mit `SyncError::Io(TimedOut)`, der Platz wird frei, der Wächter verbindet neu.

- [ ] **Step 1: Failing tests** in `liveness.rs`, mit einem TCP-Vermittler zwischen A und B, der auf
  Befehl nichts mehr weiterleitet, die Verbindungen aber offen lässt (`ping_ms: 100`, `dead_ms: 400`):
  - `silent_peer_ends_the_session`: Vermittler stumm → in 2 s ist `sessions()` auf beiden Seiten leer
    und `status()[0].connected == false`.
  - `reconnects_after_silence`: danach Vermittler für neue Verbindungen offen → in 5 s wieder
    verbunden; eine währenddessen auf B angelegte Notiz ist auf A.
  - `long_import_is_not_death`: Haken hält das Einspielen auf B 3 × `dead_ms` lang an → die Sitzung
    bleibt dieselbe (`node.epoch` unverändert).
  - `idle_connection_stays`: 5 × `dead_ms` ohne Änderung → dieselbe Sitzung.
- [ ] **Step 2:** `cargo test -p weile-sync --test liveness` → schlägt fehl (Sitzung bleibt bestehen).
- [ ] **Step 3: Implement** nach den Vorgaben.
- [ ] **Step 4:** Test grün, dann alle Prüfungen aus den Global Constraints.
- [ ] **Step 5: Commit** „Sync: Tote Verbindungen erkennen und neu aufbauen“.

### Task 2: Protokoll vor der ersten Auslieferung härten

**Files:**
- Modify: `crates/weile-sync/src/{msg,hello,pairing,session,node,lib}.rs`
- Test: `crates/weile-sync/tests/pairing.rs`, `node.rs`

**Interfaces:**
- Produces:
  - `Msg::Ack { covers, vector }` mit `vector` als Pflichtfeld.
  - `Running::allow_pairing(&self, for_: Option<Duration>)` (`None` = sofort aus);
    `Running::pairing_allowed_until(&self) -> Option<i64>` (ms). Vorgabe nach `start`: aus.
  - `Msg::Leave`; `Running::leave(&self) -> Vec<String>`: schickt `Leave` an alle verbundenen
    Gegenstellen, wartet je höchstens 5 s auf deren `Bye`, liefert die Namen der Geräte, die es
    **nicht** bestätigt haben.
  - `pub enum RejectCode { NotPaired, Removed, OtherLibrary, KeyConflict, PairingClosed, Busy, Declined }`;
    `SyncError::Rejected { code: Option<RejectCode>, message: String }`. Der Text entsteht immer auf
    dem anzeigenden Gerät aus dem Code (Sprache dieses Geräts); fremder Text wird nie angezeigt.
  - `hello::clean_name(&str) -> String`: entfernt Steuer- und Bidi-Zeichen (U+0000–001F, 007F–009F,
    200B–200F, 202A–202E, 2060–2069, FEFF), höchstens 64 Zeichen, leer → „?“.

Vorgaben: Wer `Leave` empfängt, ruft für die Gegenstelle **dieser** Sitzung `remove_peer` auf (Kennung
aus der TLS-Sitzung, nie aus der Nachricht) und antwortet mit `Bye`. Die Kopplungs-Begrüßung trägt
statt `library_id` den Wert `SHA-256("weile-library" ‖ X ‖ library_id)` als hex, `X` = TLS-Exporter;
verschieden → `OtherLibrary`, bevor ein Code erscheint. Die Sitzungs-Begrüßung bleibt unverändert (dort
ist die Gegenstelle schon geprüft).

- [ ] **Step 1: Failing tests:** `ack_without_vector_is_a_protocol_error`;
  `pairing_is_refused_until_allowed` (Code `PairingClosed`, auf keiner Seite ein `PairingRequest`; nach
  `allow_pairing(Some(1 s))` klappt es, nach Ablauf wieder abgelehnt);
  `joining_also_needs_allow_pairing`; `leave_removes_the_device_everywhere` (drei Geräte: B verlässt,
  A und C führen B nicht mehr, Bs Schlüssel wird abgewiesen, Rückgabe leer);
  `leave_names_unreachable_devices`; `pairing_hello_hides_the_library_id` (Rahmen mitlesen, die
  Kennung kommt nicht vor); `other_library_is_refused_before_the_code`;
  `names_are_cleaned` (`"a\u{202E}b\n"` → `"ab"`).
- [ ] **Step 2:** Einzeln laufen lassen → schlagen fehl.
- [ ] **Step 3: Implement.** Bestehende Tests, die koppeln, rufen vorher `allow_pairing` auf.
- [ ] **Step 4:** Alle Prüfungen grün.
- [ ] **Step 5: Commit** „Sync: Kopplung nur auf Wunsch, Abmelden, Fehlerarten statt fremder Texte“.

### Task 3: Ereignisse und mehrere Adressen

**Files:**
- Modify: `crates/weile-sync/src/{node,session,join,attachments,lib}.rs`
- Test: `crates/weile-sync/tests/node.rs`, `join.rs`

**Interfaces:**
- Produces:
  - `pub enum NodeEvent { Imported { documents: Vec<String>, people: Vec<String>, removed: Vec<SyncObject>, restored_from_trash: Vec<SyncObject>, calendars: bool }, AttachmentArrived { hash: String }, StatusChanged }`
  - `Config.events: Option<mpsc::UnboundedSender<NodeEvent>>` (Vorgabe `None`).
  - `pub async fn first_reachable(addrs: &[SocketAddr]) -> Option<SocketAddr>`: alle gleichzeitig,
    je 2 s Zeitgrenze, erste gelungene TCP-Verbindung gewinnt.
  - `Running::connect(&self, device_id: &str, addrs: Vec<SocketAddr>)`: merkt sich die Liste, der
    Wächter probiert bei jedem Versuch `first_reachable`; eine **laufende Sitzung bleibt bestehen**.
  - `pub enum JoinPhase { WaitingForCode, Snapshot { done: u64, total: u64 }, Replacing, Attachments { left: usize } }`
    und `join(config, config_dir, address, requests, progress: Option<&watch::Sender<JoinPhase>>)`.
- Consumes: Task 1, 2.

Vorgaben: `StatusChanged` bei Sitzungsbeginn und -ende, neuem `last_sync`, Pause, neuer Gegenstelle,
Entfernen; höchstens alle 250 ms. Eine Verbindung, die ohne ein einziges Byte wieder schließt, ist
eine Erreichbarkeitsprobe und zählt nicht in `rejected_attempts`.

- [ ] **Step 1: Failing tests:** `import_reports_changed_documents`; `first_reachable_skips_dead_addresses`
  (`[192.0.2.1:9, echte]` → die echte, unter 3 s); `connect_keeps_a_running_session`;
  `address_change_is_followed` (B startet auf neuem Port, `connect` mit beiden Adressen → verbunden);
  `probe_is_not_a_rejected_attempt`; `join_reports_progress` (Reihenfolge der Phasen, `done == total`
  am Ende des Schnappschusses).
- [ ] **Step 2:** Schlagen fehl. **Step 3: Implement.** **Step 4:** Alle Prüfungen grün.
- [ ] **Step 5: Commit** „Sync: Ereignisse für die Oberfläche, mehrere Adressen, Fortschritt“.

### Task 4: Geräte finden (mDNS)

**Files:**
- Create: `crates/weile-sync/src/discovery.rs`; Modify: `Cargo.toml`, `lib.rs`
- Test: Modultests in `discovery.rs`

**Interfaces:**
- Produces:
```rust
pub const SERVICE: &str = "_weile-sync._tcp.local.";
pub struct Announce { pub device_id: String, pub name: String, pub library_id: String, pub port: u16, pub env: &'static str }
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Found { pub device_id: String, pub name: String, pub library_hash: String, pub addrs: Vec<SocketAddr> }
pub struct Discovery { /* ServiceDaemon */ }
impl Discovery {
    pub fn start(a: Announce) -> Result<Discovery>;
    pub fn found(&self) -> watch::Receiver<Vec<Found>>; // ohne eigenes Gerät, nur gleiche `env`, nach Name sortiert
    pub fn stop(self);
}
pub fn library_hash(library_id: &str) -> String; // erste 16 hex von SHA-256("weile-library-mdns" ‖ id)
fn parse(txt: &BTreeMap<String, String>, addrs: &[IpAddr], port: u16, own: &Announce) -> Option<Found>;
```

Vorgaben: Instanzname = `device_id`, TXT `v=1`, `d`=deviceId, `n`=Gerätename, `l`=`library_hash`,
`e`=`prod|test|dev`. Adressen mit `enable_addr_auto`. Reihenfolge in `addrs`: private IPv4, übrige
IPv4, IPv6 ohne Link-lokal; Loopback und Link-lokal entfallen. Alles aus mDNS ist **ungeprüft** und nur ein Hinweis auf eine Adresse:
Kennung mit `valid_device_id`, Name mit `clean_name`; höchstens 50 Einträge. Vertrauen entsteht
allein durch TLS und Kopplung.

- [ ] **Step 1: Failing tests** gegen `parse` und `library_hash`: eigenes Gerät, andere `env`, fremde
  `v`, ungültige Kennung → `None`; Reihenfolge und Filter der Adressen; Bidi-Zeichen im Namen weg;
  `library_hash` ist 16 hex lang und enthält die Kennung nicht. Dazu
  `two_daemons_find_each_other` mit `#[ignore]` (braucht Multicast).
- [ ] **Step 2:** Schlagen fehl. **Step 3: Implement.**
- [ ] **Step 4:** Alle Prüfungen grün; zusätzlich einmal
  `cargo test -p weile-sync two_daemons -- --ignored` und das Ergebnis im Bericht nennen (darf im
  Container an fehlendem Multicast scheitern).
- [ ] **Step 5: Commit** „Sync: Geräte im lokalen Netz finden (mDNS)“.

### Task 5: Kern: Einstellungen einstufen, Sperrzeiten, Aufräumen

**Files:**
- Modify: `crates/weile-core/src/{library,backup,attachments}.rs`, `sync/{device,peers}.rs`;
  `crates/weile-sync/src/{attachments,join,node}.rs`; `src-tauri/src/second_backup.rs`
- Test: `crates/weile-core/tests/sync_peers.rs`, `src-tauri/src/lib.rs` (Test),
  `crates/weile-core/tests/sync_bench.rs` (`#[ignore]`)

**Interfaces:**
- Produces:
  - `library::DEVICE_SETTINGS` zusätzlich `syncEnabled`, `syncPaused`, `syncPort`, `syncName`;
    `library::SHARED_SETTINGS: &[&str] = &["contextWindow", "reminders"]`;
    `library::LIBRARY_SETTINGS: &[&str] = &["libraryId"]`.
  - `Store::document_count(&self) -> Result<usize>` (ohne Papierkorb).
  - `device.json` zusätzlich `formerIds: Vec<String>` (Vorgabe leer, höchstens 10);
    `device::former_ids(config_dir: &Path) -> Vec<String>`; `renew` und der Beitritt tragen die alte
    Kennung dort ein; `prune_device(dir, now, tags: &[String])`.
  - `Store::open_reader(&self) -> Result<rusqlite::Connection>` (nur lesend, für `VACUUM INTO`).

Vorgaben: Hashen großer Anhänge und `VACUUM INTO` laufen **ohne** die Sperre des gemeinsamen Store;
unter der Sperre nur Prüfen des Ziels, Umbenennen, Metadaten. `weile_sync::start` löscht liegen
gebliebene `.snapshot-*.tmp` und `attachments/.part/*`; `.part` kommt nie in Sicherungen.

- [ ] **Step 1: Failing tests:** `every_setting_key_is_classified` (sammelt per `include_str!` alle
  Schlüsselkonstanten aus `src-tauri/src`, `weile-core` und `weile-mail` sowie alle
  `getSetting('…')`/`setSetting('…')` der Oberfläche; jeder steht in genau einer Liste);
  `store_is_free_while_a_big_attachment_is_hashed` und `store_is_free_while_a_snapshot_is_written`
  (Haken hält die Arbeit an, `store.try_lock()` gelingt); `old_device_backups_are_pruned_too`;
  `leftover_part_files_are_swept_on_start`; `device_json_without_former_ids_loads`.
- [ ] **Step 2:** Schlagen fehl. **Step 3: Implement.** **Step 4:** Alle Prüfungen grün.
- [ ] **Step 5: Messen:** `sync_bench` legt 5 000 Notizen mit je 20 Blöcken und 3 Versionen an und misst
  `sync_digest()`. Ergebnis (Release-Build) in den Bericht und nach OPEN_ITEMS 2l. Über 500 ms: im
  Bericht als offene Entscheidung melden, nicht eigenmächtig umbauen.
- [ ] **Step 6: Commit** „Kern: Einstellungen eingestuft, Bibliothek bei großen Dateien nicht gesperrt“.

### Task 6: Manager in der App-Hülle

**Files:**
- Create: `src-tauri/src/sync/{mod,keys,manager}.rs`
- Modify: `src-tauri/Cargo.toml`, `src-tauri/src/env.rs` (`default_sync_port`, `sync_available`)
- Test: Modultests in `keys.rs`, `manager.rs`

**Interfaces:**
- Consumes: Task 1–5.
- Produces:
```rust
pub trait KeyStore: Send + Sync {
    fn load(&self, library_id: &str) -> Result<Option<Vec<u8>>, String>; // Ok(None) = keiner da
    fn save(&self, library_id: &str, pkcs8: &[u8]) -> Result<(), String>;
    fn delete(&self, library_id: &str) -> Result<(), String>;
}
pub struct SystemKeys { pub service: String }       // "{identifier}.sync", Benutzer = library_id
pub trait Sink: Send + Sync { fn emit(&self, e: SyncEvent); }
pub enum SyncEvent { Status, Pairing(Option<PairingView>), Documents(Vec<String>), People, Calendars, JoinProgress(JoinPhase) }

pub struct Settings { pub enabled: bool, pub paused: bool, pub port: u16, pub name: String } // Name-Vorgabe: Hostname
pub struct Paths { pub db_dir: PathBuf, pub backups_dir: PathBuf, pub config_dir: PathBuf }
impl Manager {
    pub fn new(store: SharedStore, keys: Arc<dyn KeyStore>, sink: Arc<dyn Sink>, paths: impl Fn() -> Paths + Send + Sync + 'static, env: Env, mdns: bool) -> Arc<Manager>;
    pub async fn start_if_enabled(&self);           // beim App-Start und nach suspend
    pub async fn enable(&self) -> Result<(), String>;
    pub async fn set_paused(&self, paused: bool) -> Result<(), String>;
    pub async fn set_port(&self, port: u16) -> Result<(), String>;   // 1024–65535, startet neu
    pub async fn set_name(&self, name: &str) -> Result<(), String>;
    pub async fn suspend(&self);                     // Knoten und mDNS aus, Einstellungen bleiben
    pub async fn shutdown(&self);                    // beim Beenden, höchstens 2 s
    pub fn status(&self) -> SyncStatus;
}
```
`SyncStatus` (serde camelCase, ts-rs): `available, enabled, paused, running, port, defaultPort, name,
error: Option<String>, removedHere, rejectedAttempts, pairingUntil: Option<i64>, peers: Vec<SyncPeerView>,
found: Vec<SyncFound>, openConflicts, openQuestions, documents`. `SyncPeerView` hat die Felder von
`PeerStatus`. `SyncFound`: `deviceId, name, sameLibrary, paired`.

Vorgaben: Der Schlüssel entsteht nur in `enable`, und nur bei `Ok(None)`. Ein `Err` des Schlüsselbunds
erzeugt nie einen neuen Schlüssel: Der alte wäre überschrieben und das Gerät stiller Fremder. Fehlt
beim Start der Schlüssel, obwohl Gegenstellen eingetragen sind → Fehler mit Hinweis auf „Wieder
verbinden“. Meldet mDNS eine gekoppelte Gegenstelle ohne Sitzung → `Running::connect`. Schlüsselbund
und Store nur in `spawn_blocking`. In PROD ist `available == false`, und alle Methoden mit Wirkung
liefern einen Fehler.

- [ ] **Step 1: Failing tests** mit `MemoryKeys` und `mdns: false`: `off_by_default_nothing_listens`;
  `enable_creates_one_key_and_reuses_it`; `locked_keychain_never_replaces_the_key` (`load` → `Err`:
  `save` wird nie aufgerufen, `status().error` gesetzt); `port_in_use_is_reported` (Text enthält die
  Portnummer, `running == false`); `pause_stops_listening_and_keeps_peers`; `prod_is_unavailable`;
  `status_never_contains_the_key`; `ports_differ_per_environment` (47331/47332/47333, keiner gleich
  einem Agenten-Port).
- [ ] **Step 2:** Schlagen fehl. **Step 3: Implement.** **Step 4:** Alle Prüfungen grün.
- [ ] **Step 5: Commit** „App: Sync-Manager mit Schlüssel im Schlüsselbund“.

### Task 7: Koppeln, Beitreten, Verlassen, Bibliothekswechsel

**Files:**
- Modify: `src-tauri/src/sync/manager.rs`, `mod.rs`, `src-tauri/src/lib.rs`, `backups.rs`, `library.rs`,
  `agent.rs`, `bindings.rs`; `src/api/generated.ts` (erzeugt)
- Test: `src-tauri/src/sync/flow_tests.rs` (zwei bzw. drei `Manager` im selben Prozess über `127.0.0.1`)

**Interfaces:**
- Produces, `Manager`:
  - `allow_pairing(&self, on: bool)` (5 min)
  - `connect_new(&self, target: Target, mode: ConnectMode) -> Result<(), String>`;
    `Target::Found { device_id } | Target::Address { text }`, `ConnectMode::Join | Reconnect`;
    `parse_address(&str, default_port: u16)` nimmt IPv4, `[IPv6]`, Hostname, jeweils mit oder ohne Port.
  - `answer_pairing(&self, ok: bool)`, `cancel_connect(&self)`
  - `remove(&self, device_id: &str)`, `leave(&self) -> Result<Vec<String>, String>`
  - `check(&self, device_id: &str)`, `resync(&self, device_id: &str) -> Result<SyncCheckReport, String>`;
    `diagnostic(&self, device_id: &str) -> Result<String, String>` (letzter Bericht als JSON)
- Produces, Befehle (alle `async`, Hauptfenster): `sync_status`, `sync_enable`, `sync_set_paused`,
  `sync_set_port`, `sync_set_name`, `sync_allow_pairing`, `sync_connect`, `sync_answer_pairing`,
  `sync_cancel_connect`, `sync_remove_peer`, `sync_leave`, `sync_check`, `sync_resync`,
  `sync_save_diagnostic` (schreibt wie `save_download`, liefert den Pfad).
- Ereignisse: `sync-changed`, `sync-pairing`, `sync-join-progress`; Einspielungen lösen die
  vorhandenen `documents-changed` (je Dokument, über 20 einmal mit `""`) und `calendar-changed` aus.

Vorgaben:
- **Beitritt:** Notizfenster schließen → Agent, Knoten und mDNS stoppen → `join` → Schlüssel für die
  **neue** `libraryId` ablegen → `syncEnabled = true` → `discard_empty_documents` und `write_lock` wie
  in `library::open_at` → Agent und Knoten starten, `second_backup::kick`, Oberfläche neu laden.
  Scheitert er: alte Bibliothek weiter offen, Agent und Knoten wie vorher. Bestand die Kopplung schon,
  wird sie auf A gelöst, sofern erreichbar; sonst nennt der Fehlertext, was zu entfernen ist.
  `SyncError::Unavailable` → `fatal` wie beim Start.
- **Wieder verbinden:** `Running::pair`. War der eigene Schlüssel entfernt (`removed_here`), vorher
  einen neuen erzeugen und den Knoten neu starten.
- **Bibliothek:** `move_library`, `open_library`, `confirm_open_library`, `create_library_from_backup`,
  `restore_backup` rufen vor dem Sperren `suspend().await` und danach in jedem Fall, auch bei Fehler,
  `start_if_enabled().await`. Nach `restore_backup` ist `syncEnabled = false` und der Schlüssel dieser
  Bibliothek gelöscht.
- **Verlassen:** `Running::leave`, dann `suspend`, `leave_sync`, Schlüssel löschen,
  `syncEnabled = false`. Notizen bleiben.
- `set_setting` lehnt alle vier `sync*`-Schlüssel ab. `RunEvent::Exit` ruft `shutdown`.

- [ ] **Step 1: Failing tests:** `join_replaces_the_library_and_syncs_both_ways` (danach auf beiden
  je eine neue Notiz → auf beiden, `sync_digest` gleich); `declined_code_changes_nothing`;
  `failed_join_restores_agent_and_node`; `leave_keeps_notes_and_removes_the_device_there`;
  `reconnect_after_restore_merges` (Sicherung zurückspielen, `Reconnect` → spätere Notizen sind wieder
  da, auf B nach der Wiederherstellung Geschriebenes auch auf A);
  `removed_device_reconnects_with_a_new_key`; `switching_library_stops_the_node_first` und
  `failed_switch_resumes_sync`; `check_reports_counts`; `addresses_are_parsed` (`192.168.1.5`,
  `192.168.1.5:47332`, `[fe80::1]:1`, `mac.local`, `""` → Fehler).
- [ ] **Step 2:** Schlagen fehl. **Step 3: Implement.** **Step 4:** Bindings erzeugen, alle Prüfungen grün.
- [ ] **Step 5: Commit** „App: Koppeln, Beitreten, Verlassen; Sync ruht beim Bibliothekswechsel“.

### Task 8: Ansicht „Sync“

**Files:**
- Create: `src/views/SyncView.tsx`, `src/views/sync.test.tsx`
- Modify: `src/api/{types,tauri,memory}.ts`, `src/App.tsx` (Route `sync`, Menü, Befehlspalette),
  `src/views/SettingsView.tsx` (Gruppe „Sync“ mit Stand und „Sync öffnen …“), `src/i18n/en.ts`, `src/styles.css`

**Interfaces:**
- Consumes: Befehle und Ereignisse aus Task 7.
- Produces, `WeileApi`: `syncStatus(): Promise<SyncStatus | null>` (`null` im Browser), `syncEnable`,
  `syncSetPaused`, `syncSetPort`, `syncSetName`, `syncAllowPairing`, `syncConnect`, `syncAnswerPairing`,
  `syncCancelConnect`, `syncRemovePeer`, `syncLeave`, `syncCheck`, `syncResync`, `syncSaveDiagnostic`,
  `onSyncChanged`, `onSyncPairing`, `onSyncJoinProgress`. `memory.ts` bekommt `putSync(status)` für Tests.

Aufbau: (1) Hinweis (immer): „Testversion: Bearbeite dieselbe Notiz nicht auf beiden Geräten
gleichzeitig. Eine offene Notiz überschreibt sonst Änderungen vom anderen Gerät.“ (2) aus:
„Sync einschalten“ mit einem Satz zu macOS „Lokales Netzwerk“ und Windows-Firewall. (3) an: Gerätename,
Schalter „Pausieren“, Geräteliste, „Gerät hinzufügen“ (zeigt „Bereit zum Koppeln, noch 4:59“ und die
eigene Adresse), „Mit einem Gerät verbinden …“. (4) Je Gerät: Stand, „Jetzt vollständig prüfen“,
„Alles neu abgleichen“, „Entfernen …“. (5) „Erweitert“: Port, abgewiesene Versuche. (6) „Verbund
verlassen …“. Leer nach 15 s Suche: „Kein Gerät gefunden“ mit Prüfliste (beide im selben Netz, „Gerät
hinzufügen“ gedrückt, macOS Datenschutz → Lokales Netzwerk, Windows-Firewall, Adresse von Hand).

- [ ] **Step 1: Failing tests:** aus/an/pausiert zeigt die richtigen Knöpfe; `null` → „Sync gibt es nur
  in der Desktop-App“, `available: false` → kein Menüpunkt, keine Gruppe; Geräteliste „Abgeglichen ·
  vor 2 Min.“ / „Nicht erreichbar seit 3 Std.“ / Pausentext; Uhrenhinweis ab 5 Min.; Prüfergebnis
  „Alles gleich: 1.234 Notizen, 56 Personen, 789 Anhänge“ bzw. Abweichungen mit „Diagnose
  speichern …“; Entfernen fragt nach und sagt „gilt auf allen Geräten und ist endgültig“; Verlassen
  fragt nach und nennt danach nicht erreichte Geräte; Hinweis nach 15 s; jeder Text hat eine englische
  Fassung (`i18n.test.ts`).
- [ ] **Step 2:** Schlagen fehl. **Step 3: Implement** im Stil von `BackupSettings.tsx`.
- [ ] **Step 4:** Alle Prüfungen grün; Bildschirmfoto hell und dunkel über die Browser-Vorschau.
- [ ] **Step 5: Commit** „Oberfläche: Ansicht Sync“.

### Task 9: Koppeln und Beitreten in der Oberfläche, Zeichen in der Kopfzeile

**Files:**
- Create: `src/components/SyncConnect.tsx`, `SyncPairing.tsx`, `SyncBadge.tsx`, `src/components/sync.test.tsx`
- Modify: `src/App.tsx`, `src/components/BackupSettings.tsx`, `src/views/LibraryView.tsx`, `src/i18n/en.ts`, `src/styles.css`

Vorgaben:
- **Verbinden:** Gerät oder Adresse wählen. Gleiche Bibliothek → „Wieder verbinden: Beide Stände werden
  zusammengeführt.“ Andere → „Die {n} Notizen auf diesem Gerät werden durch die Bibliothek von „{name}“
  ersetzt. Vorher wird eine Sicherung „vor Sync“ angelegt; sie liegt nur auf diesem Gerät und wird nach
  30 Tagen gelöscht.“ mit Kästchen „Verstanden“, erst dann „Weiter“. Bei Handeingabe wählt der Nutzer
  den Weg; Vorgabe ist Beitreten. Vor dem Start `flushAll()`.
- **Code:** Dialog über allem, auf beiden Geräten: „Steht auf „{name}“ derselbe Code?“, Code groß als
  `123 456`, „Stimmt überein“ / „Nein, abbrechen“, Ablauf nach 120 s. Ist das Fenster versteckt, holt
  `background::show_main` es nach vorn (nur während „Gerät hinzufügen“ läuft). Kein Vorgabefokus auf
  „Stimmt überein“, Enter bestätigt nicht versehentlich.
- **Beitritt läuft:** Fortschritt nach `JoinPhase`, Oberfläche gesperrt, „Abbrechen“ bis `Replacing`.
- **Zeichen** in der Kopfzeile nur bei eingeschaltetem Sync: abgeglichen, gleicht ab, nicht erreichbar,
  pausiert, Fehler; mit Text für Vorleseprogramme; Klick öffnet „Sync“. Offene Konflikte und
  Löschabfragen als Zahl.
- **Eingespieltes:** Ansichten laden über `documents-changed` neu. Ist die Notiz gerade offen, erscheint
  „Auf einem anderen Gerät geändert. Schließe die Notiz und öffne sie neu, bevor du weiterschreibst.“
  (nur Hinweis; Schutz in Etappe 4).
- **Wiederherstellen/Wechseln** bei eingeschaltetem Sync: vorher „Dieses Gerät verlässt dabei den
  Verbund. „Wieder verbinden“ holt danach auch das Neuere zurück.“ (nur beim Wiederherstellen).

- [ ] **Step 1: Failing tests** zu jedem Punkt, darunter `join_needs_the_checkbox`,
  `enter_does_not_confirm_the_code`, `join_error_keeps_the_dialog_with_the_text`,
  `cancel_is_gone_while_replacing`, `badge_is_absent_when_sync_is_off`, `open_note_shows_the_warning`,
  `restore_warns_when_synced`.
- [ ] **Step 2:** Schlagen fehl. **Step 3: Implement.** **Step 4:** Alle Prüfungen und
  `npm run test:e2e -- --trace off` grün, Bildschirmfotos der drei Dialoge.
- [ ] **Step 5: Commit** „Oberfläche: Koppeln, Beitreten und Sync-Zeichen“.

### Task 10: Systemanbindung, Prüfanleitung, Dokumentation

**Files:**
- Create: `src-tauri/Info.plist`, `docs/SYNC_TESTING.md`
- Modify: `docs/{ARCHITECTURE,UI,OPEN_ITEMS}.md`, `SECURITY.md`, `CHANGELOG.md`, Spec, dieser Plan
  („Nachträge aus der Umsetzung“ für Etappe 4)

Vorgaben: `Info.plist` enthält nur `NSLocalNetworkUsageDescription` („Weile gleicht deine Notizen direkt
mit deinen anderen Geräten im lokalen Netz ab. / Weile syncs your notes directly with your other
devices on the local network.“) und `NSBonjourServices` = `["_weile-sync._tcp"]`. Tauri führt die Datei
mit der erzeugten zusammen.

- [ ] **Step 1: Failing test** `info_plist_names_the_service` in `src-tauri` (Datei enthält beide
  Schlüssel und den Dienst aus `weile_sync::discovery::SERVICE` ohne `.local.`).
- [ ] **Step 2: Implement** und `docs/SYNC_TESTING.md`: Prüfliste für Windows und Mac mit dem
  **TEST-Build** und eigener Testbibliothek: Firewall- und Netzwerk-Abfrage, Finden, Code, Beitritt mit
  Anhang, beide Richtungen, Mac zuklappen und nach 10 min öffnen, anderes WLAN und zurück, Neustart
  beider, Bibliothek wiederherstellen und wieder verbinden, Entfernen, Verlassen, Schlüsselbund gesperrt;
  je Punkt erwartetes Ergebnis und Feld „gesehen“.
- [ ] **Step 3: Dokumentation:** Spec-Abweichungen 1–8, Entscheidungen V1/V2; OPEN_ITEMS 2l: Erledigtes
  streichen, „src-tauri im Container nicht baubar“ berichtigen, Messwert aus Aufgabe 5; offen
  aufnehmen: macOS-Erlaubnis kann bei ad hoc signierten Builds nach jedem Update erneut nötig sein;
  mDNS neben dem System-Dienst unter Windows und Ruhezustand nur auf echten Geräten prüfbar.
- [ ] **Step 4:** Alle Prüfungen grün. **Step 5: Commit** „Sync Etappe 3b: Systemanbindung und Dokumentation“.

## Reihenfolge

1 → 2 → 3 → 4 → 5 → 6 → 7 → 8 → 9 → 10. Danach Gesamtprüfung des Zweigs wie in 3a.

## Was erst auf deinen Geräten geprüft werden kann

mDNS über echtes WLAN, Firewall- und macOS-Abfragen, Schlüsselbund von Windows und macOS,
Ruhezustand. Tests im Container decken das nicht ab; dafür ist `docs/SYNC_TESTING.md`.

## Nachträge aus der Umsetzung (für den Plan von Etappe 4)

Stand 22.12.2026. Alle zehn Aufgaben sind umgesetzt; was gebaut wurde, steht in `docs/ARCHITECTURE.md`
6.21b und 6.21c, Abweichungen und Entscheidungen in der Spec unter „Abweichungen in Etappe 3b“, Offenes in
`docs/OPEN_ITEMS.md` 2m.

### Vor Etappe 4

- `docs/SYNC_TESTING.md` auf Windows und Mac durchgehen, mindestens die zehn markierten Schritte. Was dort
  auffällt (Erlaubnis für das lokale Netz, Suche nach der Erlaubnis, Ruhezustand), geht vor.

### Aufgaben

1. **Schutz offener Notizen (V1, Spec 6).** Das Wichtigste, ohne ihn kein Sync in PROD.
   - Einstieg: `documents-changed` je Notiz, `""` für viele. Es kann unveränderte Notizen nennen
     (`NodeEvent::Imported`), also erst vergleichen; das tut `DocumentView` für den heutigen Hinweis
     schon. Der Hinweis kann fehlen, wenn das Speichern dem Ereignis zuvorkommt: Der Schutz muss
     deshalb beim Speichern greifen, nicht erst beim Ereignis.
   - `save_document` behandelt jeden fehlenden Block als gelöscht. Es braucht den Stand, von dem der
     Editor ausging, um Neues von dort nicht zu löschen.
   - Gilt auch für Titel und Personen, für Notizfenster und zwei Notizen nebeneinander.
   - Bereits da: `flushAll`, `CopyUnsaved`, `Store::generation` mit `WriteDb` (schützt nur gegen eine
     **ersetzte** Bibliothek, nicht gegen eingespielte Änderungen).
2. **Sync in PROD zeigen.** `Env::sync_available`, dazu die Texte „Testversion“ in `SyncView` und die Tests
   `prod_is_unavailable` und `ports_differ_per_environment`. Vorher: Teil „Vor Etappe 4“, und klären, ob
   ohne signierten Mac-Build die Erlaubnis nach jedem Update neu nötig ist.
3. **Konflikte und Löschabfragen (Spec 4 und 10).** Zahlen, Zeichen und Platz in der Ansicht gibt es; es
   fehlen Liste, Auswahl und die Fragen. Die Wahl je Feld und der leere Titel stehen in OPEN_ITEMS 2k.
4. **„Wird von <Gerät> geladen …“ (Spec 4.8).** `NodeEvent::AttachmentArrived { hash }` gibt es, die App
   reicht es noch nicht weiter.
5. **Reparatur Stufe 3 (Spec 12).** Titel der abweichenden Notizen und die Diagnose gibt es; es fehlt
   „Stand von <Gerät> übernehmen“.

### Worauf zu achten ist

- Alles, was die Bibliothek ersetzt oder lange belegt, läuft über `Manager::exclusive`; anderes bekommt
  `busy`. Ein neuer Dialog über der App gehört in `covered` (`App.tsx`), sonst nimmt er Eingaben an.
- Schreibende Befehle nehmen `WriteDb`; sonst schlägt `every_command_is_guarded_or_reads` an.
- Die Bibliothek nie gesperrt halten, während auf den Knoten gewartet wird.
- Das Protokoll (1) und Schema 18 gingen noch nie an Nutzer. Beides darf sich ändern, bis Sync in PROD
  erscheint; Schema 18 nur, solange es keine Veröffentlichung enthält.
- In Etappe 5 kommen Einstellungen und die Regel „Mail-Eingang nur auf einem Gerät“; bis dahin
  fragt niemand nach, wenn dasselbe Postfach auf zwei Geräten eingestellt ist, und `mail_imports`
  verhindert Dubletten erst nach dem Abgleich.
