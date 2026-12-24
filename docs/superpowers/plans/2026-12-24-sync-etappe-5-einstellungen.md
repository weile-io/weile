# Sync Etappe 5: Einstellungen und Mail-Eingang – Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Einstellungen, die den Inhalt der Bibliothek betreffen, sind auf allen Geräten gleich, und Mails holt nur das
Gerät ab, das man dafür gewählt hat.

**Architecture:** Geteilte Einstellungen stehen einzeln in einer neuen Tabelle `sync_settings` und laufen als neue Art
`setting` durch Protokoll, Pakete und Prüfwerte, nach demselben Muster wie Kalender-Abos: Je Schlüssel gilt der höhere
`(hlc, origin_device)`. Listen sind in Einträge zerlegt, damit zwei Geräte sich nichts überschreiben. Auch wer Mails
abholt, ist so ein Eintrag je Gerät.

**Tech Stack:** Rust (`weile-core`, `weile-sync`, `weile-mail`, `src-tauri`), React/TypeScript, vitest, Playwright. Keine neuen
Abhängigkeiten.

**Spec:** `docs/superpowers/specs/2026-12-21-sync-design.md`, Abschnitt 5 und Etappe 5. Dazu `docs/OPEN_ITEMS.md`,
„Settings the spec does not mention“. Kalender-Abos, Personen und gesendete Erinnerungen, die die Spec in Etappe 5 nennt, sind
seit Etappe 2 und 3a fertig.

## Vom Nutzer entschieden

- **W1 (24.12.):** Bei Erinnerungen wird nur die Uhrzeit für ganztägige Aufgaben geteilt. An/aus bleibt je Gerät.
- Mail-Eingang auf einem Gerät, mit Rückfrage beim Einschalten (Spec 5).

## Abweichungen von der Spec (mit diesem Plan freigegeben)

1. **Zwei Einstellungen mehr werden geteilt:** „Meine E-Mail-Adressen“ (`calendar.myEmails`) und ausgeblendete Namensvorschläge
   (`unlinkedHidden`). Beides beschreibt den Inhalt. Ansichten (Graph, Aufgaben, Zeitleiste) bleiben je Gerät.
2. **Neues Schema 19.** Es geht nicht ohne, weil das Protokoll die erlaubten Arten in der Datenbank prüft. Beide Geräte brauchen
   danach denselben Stand; bis dahin gleichen sie nicht ab. Ältere Versionen öffnen die Bibliothek nicht mehr.
3. **„Auf beiden lassen“ ist erlaubt.** Wer zwei verschiedene Postfächer abruft, braucht das. Die Spec sieht nur das Ausschalten vor.
4. **Ausschalten wirkt erst nach dem Abgleich.** Ein Gerät ohne Verbindung holt bis dahin weiter ab. Gegen Dubletten hilft wie
   bisher `mail_imports`; holen beide dieselbe Mail ab, bevor sie sich abgleichen, entstehen zwei Notizen (Grenze, OPEN_ITEMS).

## Global Constraints

- Schema 19, Protokollversion 1. Migration 0019 ist nach dem Merge unveränderlich.
- Kein neuer Schlüssel ohne Einstufung: `every_setting_key_is_classified` muss ohne Ausnahme bestehen.
- Passwort, Server und Benutzername des Mail-Eingangs verlassen das Gerät nie. Geteilt wird nur: Gerätekennung und an/aus.
- `mail`, `mailInbox`, `mailInboxStatus` und `language` bleiben in `DEVICE_SETTINGS`.
- Gleiche Datensatzmenge ergibt gleichen Stand, egal in welcher Reihenfolge sie ankommt.
- Ohne Kopplung ändert sich für den Nutzer nichts: kein neuer Text, keine Rückfrage. PROD zeigt keinen Sync.
- Texte Deutsch und Englisch über `t()`/`tr!`, Kommentare Deutsch. Schreibende Befehle nehmen `WriteDb` oder `Checked`.
- Vor jedem Commit: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`,
  `npm run typecheck` und die Tests der berührten Teile.

## Review Focus

Was den Nutzer am ehesten trifft und die Spec nicht nennt:

1. Zwei schon gekoppelte Geräte mit **verschiedenen** Werten aktualisieren beide auf Schema 19: Danach haben sie denselben Wert,
   und beide Adresslisten sind vereinigt (Aufgabe 1).
2. Auf jedem Gerät wird ohne Verbindung eine andere eigene Adresse ergänzt: Nach dem Abgleich stehen beide da (Aufgaben 1, 2).
3. Eine offene Ansicht mit altem Stand speichert: Sie entfernt nichts, was inzwischen vom anderen Gerät kam (Aufgabe 2).
4. Der PC hat den Mail-Eingang an, das MacBook tritt bei und hat ihn auch an: Es steht da, und ein Klick löst es (Aufgaben 4, 5).
5. Eine Sicherung aus Schema 18 wird zurückgespielt oder eine neue Bibliothek daraus gemacht: Uhrzeit, Adressen und
   Ausgeblendetes bleiben (Aufgabe 1).

## Schlüssel in `sync_settings`

| Schlüssel | Wert (JSON) | bisher in `settings` |
|---|---|---|
| `contextWindowHours` | Zahl | `contextWindowHours` |
| `reminderTime` | `"HH:MM"` | `reminders.allDayTime` |
| `calendar.myEmails:<adresse>` | `true`, entfernt: `null` | Eintrag der Liste |
| `unlinkedHidden:<dokument>:<person>` | `true`, entfernt: `null` | Eintrag der Karte |
| `mailInbox:<gerätekennung>` | `true`/`false` | neu |

`reminders` bleibt in `settings` mit nur noch `{"enabled": bool}` und zieht nach `DEVICE_SETTINGS` um.

## Dateien

| Datei | Zweck |
|---|---|
| `crates/weile-core/migrations/0019_sync_settings.sql` (neu) | Tabelle, neue Art, Übernahme des Bestands |
| `crates/weile-core/src/sync/settings.rs` (neu) | Lesen, Schreiben, Prüfen geteilter Einstellungen |
| `crates/weile-core/tests/sync_settings.rs` (neu) | Tests zu Aufgabe 1 |
| `crates/weile-core/src/sync/{log,record,dag,deletion,digest,package,stamp}.rs` | neue Art einhängen |
| `src-tauri/src/{lib,reminders,mail}.rs`, `src-tauri/src/sync/*.rs`, `crates/weile-sync/src/node.rs` | Befehle, Ereignis, Mail-Regel |
| `src/components/{ContextSidebar,EventNoteDialog,CalendarSettings,MailSettings}.tsx`, `src/views/{SettingsView,TimelineView}.tsx` | Oberfläche |

---

### Task 1: Geteilte Einstellungen im Kern

**Files:** Create `0019_sync_settings.sql`, `sync/settings.rs`, `tests/sync_settings.rs`; modify `db.rs`, `library.rs`, `store.rs`,
`reminders.rs`, `sync/*` (Tabelle oben), `tests/{sync_migration,property_run/mod}.rs`.

**Produces:**

```rust
// Store
pub fn shared_setting(&self, key: &str) -> Result<Option<Value>>;            // entfernt (`null`) → None
pub fn set_shared_setting(&mut self, key: &str, value: &Value, now: i64) -> Result<()>; // gleicher Wert schreibt nichts
pub fn my_emails(&self) -> Result<Vec<String>>;                              // sortiert
pub fn set_my_email(&mut self, address: &str, mine: bool, now: i64) -> Result<()>;
pub fn unlinked_hidden(&self) -> Result<BTreeMap<String, Vec<String>>>;      // Dokument → Personen
pub fn hide_unlinked(&mut self, document: &str, person: &str, now: i64) -> Result<()>;
pub fn mail_devices(&self) -> Result<BTreeMap<String, bool>>;                // Gerätekennung → an
// ChangeKind::Setting ("setting"); ImportReport { settings: bool, .. }
```

- Tabelle: `sync_settings(key TEXT PRIMARY KEY, value TEXT NOT NULL, origin_device TEXT NOT NULL, hlc INTEGER NOT NULL, rev INTEGER NOT NULL)`.
  `sync_changes` neu aufbauen wie in 0018, mit `'setting'` in der CHECK-Klausel; `uid` des Eintrags ist der Schlüssel.
- Bestand übernehmen mit `origin_device = ''`, `hlc = 0`, `rev = 1` samt Protokolleintrag des leeren Geräts; `claim_unassigned` ordnet
  auch diese Tabelle zu. Wegen `hlc = 0` gewinnt jede spätere Änderung, bei Gleichstand die größere Gerätekennung. Adressen mit
  `lower(trim())`. Unlesbare Werte (falscher Typ) überspringen, nicht scheitern. Die alten Zeilen in `settings` löschen bzw. auf `enabled` kürzen.
- `store_foreign`: wie `Calendar` nach `(hlc, origin_device)`. Prüfen: Schlüssel 1 bis 512 Zeichen, Wert gültiges JSON bis 64 KB, sonst
  `Error::Invalid`. **Unbekannte Schlüssel** speichern und weitergeben, nicht ablehnen.
- Prüfwert und Reparatur je Schlüssel, wie bei Kalender-Abos.
- `get_setting`/`set_setting` lehnen Schlüssel aus `SHARED_SETTINGS` ab (`Error::Invalid`): So kommt niemand am Protokoll vorbei.
- `reminders::take_over_due` liest die Uhrzeit aus `sync_settings`; hat die Kopie noch Schema 18 (Sicherung), wie bisher aus `settings`.
- `setting_keys.rs`: geteilte Schlüssel werden auch an den neuen Aufrufen erkannt.

- [ ] **Step 1: Tests** in `sync_settings.rs`: `later_value_wins_in_any_order`, `emails_added_on_both_sides_are_united`,
  `removed_email_stays_removed`, `same_value_writes_no_entry`, `unknown_key_is_kept_and_forwarded`, `bad_value_is_rejected` (kein JSON, leerer
  Schlüssel, 513 Zeichen), `repair_restores_a_changed_setting`, `snapshot_brings_shared_settings`. In `sync_migration.rs`:
  `settings_move_to_schema_19` (alle vier Schlüssel, dazu ein kaputter Wert), `paired_devices_agree_after_migration` (verschiedene Uhrzeiten und
  Adressen auf zwei Geräten, danach gleicher Prüfwert), `backup_of_schema_18_keeps_shared_settings`. Eigenschaftstest: Schritte „Einstellung
  setzen“, „Adresse ergänzen“, „Adresse entfernen“.
- [ ] **Step 2:** `cargo test -p weile-core --locked` → FAIL. **Step 3:** umsetzen. **Step 4:** PASS, `sync_invariant_violations` leer.
- [ ] **Step 5: Commit** „Kern: Geteilte Einstellungen gleichen sich ab (Schema 19)“.

### Task 2: Befehle und Aufrufer

**Files:** `src-tauri/src/{lib,reminders}.rs`, `src/api/{types,tauri,memory,generated}.ts`, `src/lib/{calendar,unlinked}.ts`, die Komponenten oben.

**Consumes:** Task 1. **Produces:** Befehle `shared_settings() -> SharedSettings { contextWindowHours: number | null, myEmails: string[],
unlinkedHidden: Record<string, string[]> }`, `set_context_window(hours)`, `set_my_email(address, mine)`, `hide_unlinked(documentId, personId)`.

- Kein Aufrufer schreibt mehr eine ganze Liste. „Mehrere Adressen auf einmal“ ruft `set_my_email` je Adresse.
- `reminders::Settings` bleibt nach außen `{enabled, allDayTime}`; `load`/`save` lesen und schreiben an zwei Stellen. `save` schreibt die Uhrzeit
  nur, wenn sie sich geändert hat (An/aus darf keine fremde Uhrzeit überstimmen).

- [ ] **Step 1: Tests:** Rust `switching_off_does_not_touch_the_time`, `time_is_shared_and_switch_is_not`; vitest: Seitenleiste blendet mit veraltetem Stand
  aus, ein inzwischen dazugekommener Eintrag bleibt; ebenso eigene Adresse ergänzen und entfernen.
- [ ] **Step 2:** FAIL → **Step 3:** umsetzen → **Step 4:** PASS, `every_setting_key_is_classified` grün → **Step 5: Commit** „Geteilte Einstellungen
  einzeln speichern“.

### Task 3: Sofort sichtbar

**Files:** `crates/weile-sync/src/node.rs`, `src-tauri/src/sync/{mod,manager}.rs`, `src/api/*`, dieselben Komponenten.

**Produces:** `NodeEvent::Imported { settings: bool, .. }`, `SyncEvent::Settings`, Fenster-Ereignis `settings-changed`,
`WeileApi.onSettingsChanged(cb): () => void`.

- Seitenleiste, Zeitleiste, Kalender-Einstellungen, Termin-Dialog und Erinnerungen laden darauf neu. Ein Feld, in dem gerade getippt wird
  (Uhrzeit, neue Adresse), behält seine Eingabe.
- Das Ereignis kommt auch bei eigenen Änderungen, damit andere Fenster folgen.

- [ ] **Step 1: Tests:** Rust: Import nur mit Einstellungen meldet genau `Settings`; zwei Geräte in `flow_tests.rs`: Zeitfenster auf A geändert, B meldet es.
  vitest: Zeitfenster wechselt in der offenen Seitenleiste; getippte Uhrzeit bleibt beim Ereignis stehen.
- [ ] **Step 2:** FAIL → **Step 3:** umsetzen → **Step 4:** PASS → **Step 5: Commit** „Einstellungen vom anderen Gerät gelten sofort“.

### Task 4: Mail-Eingang nur auf einem Gerät

**Files:** `src-tauri/src/mail.rs`, `src-tauri/src/sync/{mod,manager,review}.rs`. Test: dort und `flow_tests.rs`.

**Consumes:** `mail_devices`, `set_shared_setting`, `SyncEvent::Settings`. **Produces:** `Info.others: Vec<OtherInbox { device_id, name }>`,
`Input.turn_off: Vec<String>`, `SyncNoticeKind::MailTurnedOff`, `fn reconcile(store: &mut Store, now: i64) -> Result<Reconciled>` mit
`enum Reconciled { Unchanged, Announced, TurnedOff }`.

- `others`: Einträge mit `true`, deren Gerät in `sync_peers` steht. Eigene frühere Kennungen und entkoppelte Geräte fallen so weg.
- Speichern mit `enabled`: eigener Eintrag `true`, je Gerät in `turn_off` `false`, zusammen mit der Konfiguration unter einer Sperre. Ausschalten und
  Entfernen: eigener Eintrag `false`.
- `reconcile` vor **jedem** Abruf und nach `SyncEvent::Settings`: eingeschaltet, aber kein eigener Eintrag → `true` schreiben (Bestand, neue Kennung);
  eingeschaltet, eigener Eintrag `false` → `enabled = false` speichern, Server und Passwort bleiben, Meldung zeigen. Ohne Gerätekennung nichts tun.
- Läuft gerade ein Abruf, wird er zu Ende geführt; `reconcile` wartet darauf.

- [ ] **Step 1: Tests:** `existing_inbox_is_announced`, `turned_off_elsewhere_stops_fetching` (kein Abruf mehr, Zugangsdaten noch da),
  `turning_on_again_wins`, `unpaired_devices_are_not_listed`, `no_device_id_changes_nothing`; `flow_tests.rs`: B schaltet A aus, A meldet es genau einmal.
- [ ] **Step 2:** FAIL → **Step 3:** umsetzen → **Step 4:** PASS → **Step 5: Commit** „Mail-Eingang: Ein anderes Gerät kann ihn übernehmen“.

### Task 5: Mail-Eingang in der Oberfläche

**Files:** `src/components/MailSettings.tsx`, `src/App.tsx`, `src/api/*`. Test: `src/views/mail.test.tsx`.

- Einschalten, während `others` nicht leer ist: Dialog „„{device}“ holt schon Mails ab. Soll dieses Gerät das übernehmen?“, Knöpfe „Dort
  ausschalten“, „Auf beiden lassen“, „Abbrechen“. Unter „Auf beiden lassen“ steht: „Nur für verschiedene Postfächer: Bei demselben kann eine Mail
  zweimal als Notiz ankommen.“ Bei mehreren Geräten werden alle genannt. Wer schon eingeschaltet hat und nur speichert, wird nicht gefragt.
- Beide an (etwa nach dem Beitritt): in den Mail-Einstellungen „„{device}“ holt auch Mails ab.“ mit „Dort ausschalten“, danach „Wird dort
  ausgeschaltet, sobald es verbunden ist.“
- Hier ausgeschaltet: Meldung „Der Mail-Eingang ist hier jetzt aus: Er läuft auf einem anderen Gerät.“ mit „Einstellungen“.
- Der Dialog gehört in `covered` (`src/App.tsx`).

- [ ] **Step 1: Tests:** alle drei Antworten samt gesendetem `turn_off`, kein Dialog ohne Gegenstelle, Hinweis bei beiden an, Meldung.
- [ ] **Step 2:** FAIL → **Step 3:** umsetzen → **Step 4:** PASS → **Step 5: Commit** „Mail-Eingang: Rückfrage beim Einschalten“.

### Task 6: Probelauf und Doku

**Files:** `docs/{ARCHITECTURE,UI,OPEN_ITEMS,SYNC_TESTING}.md`, `CHANGELOG.md`, Spec (Abschnitt „Abweichungen in Etappe 5“).

- [ ] **Step 1: Zwei echte Instanzen im Container,** Bibliothek auf Schema 18 gekoppelt, dann beide aktualisiert: Zeitfenster, Uhrzeit, Adressen und Mail-Regel
  in beide Richtungen, einmal ohne Verbindung geändert. Eine Instanz auf Schema 18 lassen: verständliche Meldung statt Rohfehler.
- [ ] **Step 2: Prüfliste:** neue Schritte für Einstellungen und Mail-Eingang; Hinweis, dass beide Geräte denselben Stand brauchen (Schema 19).
- [ ] **Step 3:** Volle Tests: `cargo test --workspace --locked`, `npm run test:coverage`, `npm run test:e2e`, `node scripts/release.mjs check` → PASS.
- [ ] **Step 4: Commit** „Doku: Sync Etappe 5“.

## Nicht in dieser Etappe

- Freigabe in PROD (Etappe 4, Aufgabe 11): erst nach dem Test auf echten Geräten und dem ausdrücklichen Ja des Nutzers.
- Reparatur Stufe 3 und Wahl je Feld. Mail-Zugangsdaten teilen. Ansichten teilen.
