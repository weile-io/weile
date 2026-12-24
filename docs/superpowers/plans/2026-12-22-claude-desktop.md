# Claude Desktop anbinden: Implementierungsplan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Claude Desktop nutzt Weiles MCP-Werkzeuge über `weile --mcp-stdio`.

**Architecture:** Die laufende App legt Adresse und Token in `agent.json` ab. Dieselbe Programmdatei
startet mit `--mcp-stdio` als Brücke: Werkzeugliste aus dem eigenen `ToolRouter`, jeder Aufruf über
eine frische HTTP-Verbindung an die laufende App. Die Einstellungen zeigen den Config-Block.

**Tech Stack:** Rust, `rmcp` 3.12.1, `reqwest` 0.13.5, Tauri 2, React + TypeScript.

**Spec:** `docs/superpowers/specs/2026-12-22-claude-desktop-design.md`

## Global Constraints

- Argument genau `--mcp-stdio`; Datei genau `agent.json`, Inhalt `{"url": "...", "token": "..."}`.
- Auf stdout stehen im Brückenmodus nur MCP-Nachrichten; Diagnose nach stderr.
- Das Token erscheint weder im Config-Block noch in Meldungen.
- Kein Aufruf wird wiederholt. HTTP-Server und Schutzschichten (`http.rs`) bleiben unverändert.
- Texte für Agenten Englisch; UI-Texte über `t(...)` mit Eintrag in `src/i18n/en.ts`; Kommentare und
  Commit-Nachrichten Deutsch, Commits mit den Attributionszeilen der Sitzung.
- Keine neuen Crates außer `reqwest` als normale Abhängigkeit von `weile-mcp` und `dirs` in
  `src-tauri` (beide schon in `Cargo.lock`).

## Review Focus

1. **Claude startet vor Weile:** Werkzeuge sind da, Aufrufe klappen nach dem Start von Weile → Task 2.
2. **Token neu erzeugt oder Port geändert, während Claude läuft:** nächster Aufruf klappt → Task 2.
3. **`HTTP_PROXY` gesetzt:** `127.0.0.1` wird trotzdem direkt angesprochen → Task 2.
4. **Große Anhänge (10 MB, als Base64 rund 13,4 MB)** kommen durch die Brücke → Task 2.
5. **Pfade mit Backslash, Leerzeichen, Umlauten** ergeben gültiges JSON → Task 4.

---

### Task 1: `agent.json` schreiben und löschen

**Files:**
- Create: `crates/weile-mcp/src/endpoint.rs`
- Modify: `crates/weile-mcp/src/lib.rs`, `src-tauri/src/agent.rs`, `src-tauri/src/lib.rs` (`RunEvent::Exit`)

**Interfaces:**
- Produces: `weile_mcp::endpoint::{Endpoint, FILE}`; `FILE = "agent.json"`;
  `struct Endpoint { pub url: String, pub token: String }` (Serde, `PartialEq`, `Clone`; `Debug` von
  Hand ohne Token); `fn write(&self, dir: &Path) -> io::Result<()>`;
  `fn read(dir: &Path) -> Option<Endpoint>`; `fn remove(dir: &Path)`.

- [ ] **Step 1: Tests in `endpoint.rs`** (eigener Temp-Ordner je Test)

```rust
#[test]
fn written_endpoint_is_read_and_removed() {
    let e = Endpoint { url: "http://127.0.0.1:1/mcp".into(), token: "t".repeat(64) };
    e.write(&dir).unwrap(); // `dir` gibt es noch nicht
    assert_eq!(Endpoint::read(&dir), Some(e));
    Endpoint::remove(&dir);
    assert_eq!(Endpoint::read(&dir), None);
    Endpoint::remove(&dir); // zweites Mal: kein Fehler
}
#[test]
fn broken_file_reads_as_none() // Inhalt "{" → None
#[test]
fn debug_hides_the_token() // format!("{e:?}") enthält das Token nicht
#[cfg(unix)]
#[test]
fn only_the_user_may_read_it() // mode & 0o777 == 0o600, auch wenn vorher eine Datei mit 0o644 dalag
```

- [ ] **Step 2:** `cargo test -p weile-mcp endpoint` → schlägt fehl (Modul fehlt).
- [ ] **Step 3: Umsetzen.** Temporäre Datei `agent.json.tmp` im selben Ordner neu anlegen (Rest vorher
  löschen), unter Unix gleich mit `mode(0o600)`, dann `rename`.
- [ ] **Step 4:** Tests laufen durch.
- [ ] **Step 5: Einbau in `agent.rs`.** `start` schreibt nach Erfolg nach `library::config_dir(app)`.
  Scheitert das Schreiben, läuft der Server weiter; Meldung nach stderr. `stop` bekommt den Ordner und
  löscht die Datei; ebenso `init` bei ausgeschaltetem Zugang (Rest nach Absturz), ein gescheiterter
  `start` und `RunEvent::Exit` über neues `agent::shutdown(app)`.
- [ ] **Step 6: Test** in `agent.rs` mit Tauris Test-App (Aufbau wie `src/sync/app_tests.rs`):
  `set_enabled(true)` → `read` liefert URL und Token aus dem Status; `renew_token` → neues Token in der
  Datei; `set_enabled(false)` → `None`. Freien Port über `KEY_PORT` setzen.
- [ ] **Step 7:** `cargo test -p weile-mcp -p weile-app agent` → grün. Commit
  „Agent: Adresse und Token für die Brücke ablegen“.

### Task 2: Brücke

**Files:**
- Create: `crates/weile-mcp/src/bridge.rs`, `crates/weile-mcp/tests/bridge.rs`
- Modify: `crates/weile-mcp/Cargo.toml`, `crates/weile-mcp/src/lib.rs`, `crates/weile-mcp/src/server.rs`

**Interfaces:**
- Consumes: `Endpoint::read(dir)` aus Task 1.
- Produces: `weile_mcp::bridge::Bridge::new(config_dir: PathBuf) -> Bridge` (`ServerHandler`, `Clone`);
  `async fn weile_mcp::bridge::run_stdio(config_dir: PathBuf) -> Result<(), String>`;
  in `server.rs` `pub(crate) fn tools() -> Vec<Tool>` und `pub(crate) fn info() -> ServerConfig`, die
  auch `WeileServer` benutzt.

- [ ] **Step 1: Abhängigkeiten.** `rmcp` zusätzlich `client`, `transport-io`,
  `transport-streamable-http-client-reqwest`; `reqwest` 0.13.5 ohne Standard-Features von `dev` nach
  `dependencies` (`json` bleibt für die Tests).
- [ ] **Step 2: Tests in `tests/bridge.rs`.** Brücke und ein `rmcp`-Client hängen an
  `tokio::io::duplex`; Gegenstelle ist `weile_mcp::start` mit einem Store wie in `tests/http.rs`
  (gemeinsamen Aufbau nach `tests/support/` ziehen).

```rust
lists_the_same_tools_as_the_server      // Namen und Schemas gleich, ohne agent.json
call_reaches_the_app                    // list_notes enthält "Wattturnier Planung"; genau 1 Zugriff gezählt
says_so_when_weile_is_not_running       // ohne Datei und mit totem Port: is_error, Text enthält "Weile is not running"
works_once_weile_starts                 // erst Fehler, dann Server starten + Datei schreiben, derselbe Client: Erfolg
follows_a_new_token_and_port            // zweiter Server, Datei ersetzt: Erfolg
refused_calls_stay_refused              // create_note ohne Freigabe: is_error mit dem Text des Servers
large_attachment_comes_through          // read_attachment einer 10-MB-Datei: vollständiger Inhalt
broken_connection_is_not_retried        // Gegenstelle nimmt tools/call an, zählt und trennt: Zähler 1, Text enthält "may have been carried out"
```

  Proxy: eigene Testdatei `tests/bridge_proxy.rs` mit nur einem Test (Umgebungsvariablen gelten
  prozessweit): `HTTP_PROXY=http://127.0.0.1:9` setzen, Aufruf klappt.
- [ ] **Step 3:** `cargo test -p weile-mcp --test bridge` → schlägt fehl.
- [ ] **Step 4: Umsetzen.** `call_tool`: `Endpoint::read`, Client mit `reqwest::Client::builder()
  .no_proxy()`, `auth_header(token)`, `reinit_on_expired_session(false)`, `max_sse_event_size` und
  `max_json_response_size` je 32 MiB; verbinden, `call_tool` weiterreichen, Verbindung schließen.
  Fehler **beim Verbinden** → Text aus Spec, Verhalten 4. `ServiceError::McpError` unverändert
  weiterreichen. Andere Fehler **nach dem Senden** → „The connection to Weile broke off. The call may
  have been carried out; check before repeating it.“ Beide als `CallToolResult::error`.
- [ ] **Step 5:** `cargo test -p weile-mcp` → grün; `cargo clippy --workspace --all-targets -- -D warnings`.
- [ ] **Step 6: Commit** „MCP: Brücke von stdio zum laufenden Weile“.

### Task 3: Start mit `--mcp-stdio`

**Files:**
- Create: `src-tauri/src/mcp_stdio.rs`, `src-tauri/tests/mcp_stdio.rs`
- Modify: `src-tauri/src/lib.rs` (`run`), `src-tauri/Cargo.toml` (`dirs`), `.github/workflows/bundle.yml`

**Interfaces:**
- Consumes: `weile_mcp::bridge::run_stdio`.
- Produces: `mcp_stdio::ARG = "--mcp-stdio"`; `fn mcp_stdio::run(identifier: &str) -> i32` (Exitcode).

- [ ] **Step 1: Test** `src-tauri/tests/mcp_stdio.rs`: `env!("CARGO_BIN_EXE_weile")` mit `--mcp-stdio`
  starten, eigenes `HOME`/`XDG_CONFIG_HOME`, ohne `DISPLAY`; `initialize`,
  `notifications/initialized`, `tools/list` als Zeilen schreiben. Erwartet: jede Zeile auf stdout ist
  JSON-RPC, die Liste enthält `search_notes`, nach Schließen von stdin endet der Prozess binnen 5 s
  mit Code 0.
- [ ] **Step 2:** Test schlägt fehl.
- [ ] **Step 3: Umsetzen.** In `run()` direkt nach `env::configure(&mut context)`, vor jedem Plugin:
  bei `ARG` in den Argumenten `std::process::exit(mcp_stdio::run(&context.config().identifier))`.
  Ordner: `dirs::config_dir()?.join(identifier)` (so auch Tauris `app_config_dir`). Eigene
  Tokio-Laufzeit; `exit` statt Rückkehr, weil ein offenes stdin die Laufzeit sonst aufhält.
- [ ] **Step 4:** Test läuft durch; danach `cargo test --workspace`.
- [ ] **Step 5: Bundle-Workflow.** Nach „Installer bauen“ ein Schritt (bash), der dieselben drei
  Nachrichten an das gebaute Release-Programm schickt und `search_notes` in der Ausgabe verlangt.
  Pfade: `target/release/weile-test` bzw. `weile` (`prod`), Windows mit `.exe`, macOS unter
  `target/universal-apple-darwin/release/`; Linux zusätzlich das AppImage mit
  `APPIMAGE_EXTRACT_AND_RUN=1`. Das prüft vor allem das GUI-Programm unter Windows.
- [ ] **Step 6: Commit** „Start als MCP-Brücke mit --mcp-stdio“.

### Task 4: Einstellungen

**Files:**
- Modify: `src-tauri/src/agent.rs`, `src/api/generated.ts` (erzeugt), `src/views/SettingsView.tsx`,
  `src/i18n/en.ts`, `src/styles.css`
- Test: `src-tauri/src/agent.rs`, `src/views/agent.test.tsx`, `src/views/settings.test.tsx` (Fixture)

**Interfaces:**
- Produces: `AgentStatus.program: string | null` (Pfad für die Config, `null` bei App Translocation);
  Rust `fn program_from(appimage: Option<OsString>, exe: PathBuf) -> Option<String>`;
  TS `export function claudeDesktopConfig(program: string): string`.

- [ ] **Step 1: Rust-Tests**

```rust
// AppImage gewinnt; sonst das Programm selbst; verschobene App: None
assert_eq!(program_from(Some("/home/x/Weile.AppImage".into()), "/tmp/.mount_W/usr/bin/weile".into()).as_deref(), Some("/home/x/Weile.AppImage"));
assert_eq!(program_from(None, "/usr/bin/weile".into()).as_deref(), Some("/usr/bin/weile"));
assert_eq!(program_from(None, "/private/var/folders/a/AppTranslocation/B/d/Weile.app/Contents/MacOS/weile".into()), None);
```

- [ ] **Step 2: Umsetzen**, Feld in `refresh` füllen, dann
  `WEILE_UPDATE_BINDINGS=1 cargo test -p weile-app bindings`.
- [ ] **Step 3: Frontend-Tests** in `agent.test.tsx` (Fixture: `program: '/usr/bin/weile'`)

```ts
const p = 'C:\\Program Files\\Weile für mich\\weile.exe';
expect(JSON.parse(claudeDesktopConfig(p))).toEqual({ mcpServers: { weile: { command: p, args: ['--mcp-stdio'] } } });
// Zugang an: Feld /Für Claude Desktop/ zeigt claudeDesktopConfig('/usr/bin/weile'), auch nach „Anzeigen“ ohne TOKEN
// Knopf „Konfiguration für Claude Desktop kopieren“ schreibt genau diesen Text in die Zwischenablage
// program: null → kein Feld, Hinweis /in den Ordner „Programme“ verschieben/
// Zugang aus → weder Feld noch Hinweis
```

- [ ] **Step 4: Umsetzen** unter dem Block für Claude Code: schreibgeschütztes `textarea`
  (`JSON.stringify(…, null, 2)`), eigener „Kopiert“-Zustand. Texte (Deutsch / Englisch):
  - „Für Claude Desktop (Konfigurationsdatei):“ / „For Claude Desktop (configuration file):“
  - „In Claude Desktop: Einstellungen → Entwickler → Konfiguration bearbeiten. Gibt es dort schon „mcpServers“, nur den Eintrag „weile“ ergänzen. Danach Claude Desktop ganz beenden und neu starten. Weile muss laufen.“ /
    „In Claude Desktop: Settings → Developer → Edit Config. If “mcpServers” is already there, add only the “weile” entry. Then quit Claude Desktop completely and start it again. Weile must be running.“
  - „Konfiguration für Claude Desktop kopieren“ / „Copy configuration for Claude Desktop“ (`aria-label`, sichtbar „Kopieren“)
  - „Für Claude Desktop Weile zuerst in den Ordner „Programme“ verschieben und neu starten.“ /
    „For Claude Desktop, first move Weile to the Applications folder and restart it.“
- [ ] **Step 5:** `npm run typecheck && npm test && cargo test -p weile-app` → grün. Ansicht im Browser
  bei 1100 und 400 px ansehen (kein Überlauf).
- [ ] **Step 6: Commit** „Einstellungen: Config-Block für Claude Desktop“.

### Task 5: Dokumentation und Abnahme

**Files:** Modify: `README.md`, `CHANGELOG.md`, `SECURITY.md`, `docs/ARCHITECTURE.md` (6.9),
`docs/UI.md` (7d), `docs/OPEN_ITEMS.md` (4b)

- [ ] **Step 1: README** „Connecting AI agents“: Abschnitt Claude Desktop (Block, Schritte, Weile muss
  laufen, unter Windows vor Updates Claude Desktop beenden). **CHANGELOG** unter „Added“.
- [ ] **Step 2: ARCHITECTURE 6.9:** Brücke, `agent.json`, höchstens einmal senden, verworfene Wege.
  **SECURITY:** Token auch in `agent.json`. **UI.md 7d:** der neue Block.
- [ ] **Step 3: OPEN_ITEMS 4b:** Eintrag „Claude Desktop“ ersetzen; offen: echtes Claude Desktop auf
  macOS und Windows, Store-Fassung unter Windows, Bundle-Prüfung bis zum ersten Lauf.
- [ ] **Step 4: Volle Prüfung:** `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`,
  `cargo test --workspace --locked`, `npm run typecheck`, `npm run test:coverage`, `npm run test:e2e`.
- [ ] **Step 5: Commit** „Doku: Claude Desktop“.

**Abnahme von Hand (Nutzer):** TEST-Build installieren, Block eintragen, Claude Desktop **vor** Weile
starten, Weile starten, „Welche Notizen habe ich diese Woche?“ fragen, Token neu erzeugen, noch einmal
fragen; im Zugriffsprotokoll stehen beide Aufrufe.
