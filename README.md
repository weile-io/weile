# Weile

*Früher „context“ – umbenannt am 13.12.2026. Beim ersten Start übernimmt Weile die Bibliothek der
früheren App (ohne zu kopieren; der Ort steht danach in Weiles `location.json`).*

Desktop-App für Notizen, bei der der **Zeitpunkt** der Bezugspunkt ist: Dokumente hängen an einer
Ankerzeit, die Timeline ist die Startansicht, und jedes Dokument zeigt, was zeitlich drumherum
passiert ist. Jeder Block hat eine eigene Versionsgeschichte.

Stack: **Tauri 2 · Rust · SQLite · React + TypeScript · BlockNote**.
Hintergrund und Entscheidungen: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md),
[docs/UI.md](docs/UI.md). Was noch fehlt oder ungeprüft ist:
[docs/OFFENE_PUNKTE.md](docs/OFFENE_PUNKTE.md).

## Stand (Phase 4 + Schnellnotiz + Hintergrundbetrieb + KI-Agenten + Personen + Aufgaben + Nebeneinander + Block-Historie)

- Timeline nach Tagen mit maßstabsgetreuer Zeitachse; Klick auf die Achse legt ein Dokument zu
  diesem Zeitpunkt an.
- Neues Dokument mit „+ Neu“ oder `Strg/⌘ + N`, Cursor sofort im Editor.
- Ankerzeit als große Überschrift; ändern per Texteingabe („gestern 15 Uhr“, „Mo 9:00“,
  „vor 2 Stunden“, „3.12. 14:00“).
- Optionaler Titel, BlockNote-Editor mit automatischem Speichern.
- `@` verlinkt ein anderes Dokument, `#` setzt ein Tag.
- Navigation: `Esc` zurück zur Timeline, `Strg/⌘ + [` / `]` zurück/vor.
- Backend (in `crates/context-core`, vollständig getestet): Block-Historie mit Rekonstruktion zu
  jedem Zeitpunkt, zeitlich nahe und parallel bearbeitete Dokumente, Backlinks, Volltextsuche,
  Papierkorb mit endgültigem Löschen.
- Kontext-Seitenleiste im Dokument: „Zeitlich nah“ (Zeitfenster ±1 h … ±1 Monat, wird
  gespeichert), „Parallel bearbeitet“, „Backlinks“. Klick zeigt eine Vorschau, Doppelklick öffnet.
- Historie: Schieberegler über alle Bearbeitungsstände, frühere Stände schreibgeschützt mit
  hervorgehobenen Änderungen gegenüber dem Stand davor (entfernte Blöcke durchgestrichen an ihrer
  alten Stelle), „Diesen Stand wiederherstellen“.
- Historie pro Block: Uhr am linken Blockrand (oder `Strg/⌘ + Umschalt + H`) zeigt alle Fassungen
  dieses Blocks mit Wort-Diff; eine Fassung lässt sich einzeln wiederherstellen.
- „Gehe zu“ in der Befehlspalette: `Strg/⌘ + K`, dann z. B. „gestern“, „3.11.“ oder „letzten
  Montag“ springt in der Timeline zu diesem Tag.
- Suche oben in der Timeline (Wörter als Präfix, `#tag` als Filter). Treffer sind im Text
  hervorgehoben und auf der Zeitachse markiert.
- Befehlspalette `Strg/⌘ + K`: Dokumente finden und öffnen, Befehle (neu, Timeline, Papierkorb,
  Export).
- Löschen mit „Rückgängig“, Papierkorb mit Wiederherstellen und endgültigem Löschen.
- Anhänge: Dateien in die Timeline ziehen legt eine Notiz an (Zeitpunkt = Aufnahme- bzw.
  Änderungsdatum der Datei), in eine Notiz ziehen oder einfügen setzt sie dort ein. Bilder, PDF,
  Audio/Video und Text/Code werden angezeigt, alles andere als Karte mit „Öffnen“.
- Automatische Backups der Datenbank (täglich und vor jeder Aktualisierung, geprüft mit
  `integrity_check`, aufbewahrt 7 Tage/4 Wochen/12 Monate) mit Wiederherstellen unter
  „…“ → Backups (eigene Ansicht, auch in der Befehlspalette); Zielordner wählbar (Standard `backups/` neben der Datenbank).
- Export in einen wählbaren Ordner (Systemdialog, merkt sich die Wahl; anfangs Downloads): `json/`
  (verlustfrei, mit Historie, Personen unter `json/personen/`), `markdown/` (mit YAML-Frontmatter
  und Obsidian-Links), `anhaenge/` (die Dateien der Anhänge) und `personen.vcf`. Der vCard-Export allein landet im selben Ordner.
- Tastenkürzel passend zur Plattform beschriftet (⌘ bzw. Strg). Übersicht mit `Strg/⌘ + /`;
  `/` springt ins Suchfeld der Timeline.
- Systemweite Schnellnotiz mit `Strg/⌘ + Alt + N` (änderbar): neues Dokument zum Zeitpunkt des
  Tastendrucks, solange die App läuft. Unter Linux nur mit X11, nicht unter Wayland.
- Aufgaben: jede Checkliste (`/` → „Checkliste“) ist eine Aufgabe. Die Ansicht „Aufgaben“ zeigt
  alle offenen Aufgaben nach Dokument, Abhaken geht direkt dort und landet in der Historie des
  Dokuments. Erledigte sind darunter aufklappbar.
- Dokumentkarten in Timeline und Seitenleiste zeigen offene Aufgaben und die nächste Fälligkeit;
  ein Klick auf eine Aufgabe in der Liste springt direkt zu ihr ins Dokument.
- Fälligkeit: `/` → „Fälligkeit“ setzt ein Datum („morgen“, „Fr 14 Uhr“, „nächste Woche“) als
  Chip in die Aufgabe; Klick darauf ändert es. Die Aufgabenansicht gliedert in Überfällig, Heute,
  Demnächst und Ohne Fälligkeit und kann die Fälligkeit auch selbst setzen.
- Zwei Dokumente nebeneinander: „Daneben öffnen“ (oder `Strg/⌘ + Klick`) in der
  Kontext-Seitenleiste, in der Befehlspalette `Strg/⌘ + Enter`. Beide sind bearbeitbar, ⇄ tauscht.
- Autostart beim Anmelden (abschaltbar, Standard aus, unter `Strg/⌘ + /`): startet versteckt
  mit Tray-Symbol, damit Schnellnotiz und Erinnerungen ab der Anmeldung wirken.
- Erinnerungen (Desktop): Systemmeldung, wenn eine Aufgabe fällig wird (ganztägige um 9:00,
  einstellbar unter `Strg/⌘ + /`); Klick öffnet die Aufgaben. Nur solange die App läuft.
- Personen mit Kontaktdaten, Firma, Abteilung, Position, Adressen, Geburtstag, Links und Notiz;
  Änderungen mit Verlauf. Liste nach Firma gruppiert, mit Suche und Firmenfilter. Im Text mit `@`
  erwähnen; die Personenseite zeigt alle Notizen mit der Person, die Seitenleiste im Dokument die
  erwähnten Personen (mit Stand zur Ankerzeit). vCard-Import (2.1/3.0/4.0, Duplikate werden
  übersprungen) und -Export (3.0).
- Weiterlaufen im Hintergrund: Schließen versteckt das Fenster (abschaltbar, beim ersten Mal wird
  gefragt). Tray-Symbol mit „Weile öffnen“, „Neue Notiz“, „Beenden“; Beenden auch mit
  `Strg/⌘ + Q`. Ein zweiter Start holt das laufende Fenster nach vorn.
- Zugang für KI-Agenten über MCP (Model Context Protocol), standardmäßig aus: Einschalten unter
  `Strg/⌘ + /` → „Zugang für KI-Agenten“. Agenten können suchen, lesen (auch frühere Stände) und
  den zeitlichen Kontext abfragen, Personen nachschlagen, auf Wunsch neue Notizen und Personen
  anlegen. Siehe unten.
- Automatische Updates (nur veröffentlichte Versionen, siehe „Updates veröffentlichen“): Weile
  sucht beim Start und alle 6 Stunden nach einer neuen Version und meldet sie; installiert wird
  erst nach Klick auf „Installieren und neu starten“. Jedes Update ist signiert und wird vor der
  Installation geprüft. Abschaltbar unter `Strg/⌘ + /` → „Updates“, dort auch „Jetzt suchen“;
  in der Befehlspalette „Nach Updates suchen“.

## KI-Agenten anbinden (MCP)

Solange Weile läuft, lauscht ein MCP-Server auf `http://127.0.0.1:47321/mcp` (nur dieser
Rechner, Bearer-Token). Die Einstellungen zeigen Adresse, Token und den fertigen Befehl für
Claude Code:

```bash
claude mcp add --transport http weile http://127.0.0.1:47321/mcp --header "Authorization: Bearer <token>"
```

Werkzeuge: `search_notes`, `list_notes`, `read_note` (Markdown, mit `at` frühere Stände),
`context_around` (zeitlich nah, parallel bearbeitet, Backlinks), `note_history`,
`search_people`, `read_person` (Firma, Abteilung, Position, Notizen mit der Person, Wechsel im
Verlauf, mit `at` der damalige Stand) und – nur wenn erlaubt – `create_note` und `create_person`.
Bestehende Notizen und Personen ändert ein Agent nie. Kontaktdaten von Personen (E-Mail, Telefon,
Adresse, Geburtstag, Notiz) sieht er nur, wenn sie eigens freigegeben sind. Dokumente mit `#privat` und im
Papierkorb sieht er nicht. Was ein Agent liest, geht an den Anbieter seines Sprachmodells.
Details: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md), Abschnitt 6.9.

Ohne App zum Ausprobieren: `cargo run -p context-mcp --example serve -- /pfad/zu/test.db`
(gibt Adresse und Token aus; nicht auf die echte Datenbank richten, während die App läuft).

## Entwickeln

Voraussetzungen: Rust (stable), Node.js 22, unter Linux zusätzlich
`libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev`.

```bash
npm install
npm run tauri dev        # Desktop-App mit Hot Reload
npm run dev              # nur Oberfläche im Browser, mit Beispieldaten im Speicher (ohne Rust)
```

Die Bibliothek (`context.db`, `attachments/`, `backups/`) liegt standardmäßig im
App-Datenverzeichnis des Systems; unter „…“ → Speicherort lässt sie sich in einen anderen Ordner
verschieben oder eine vorhandene Bibliothek öffnen. Der gewählte Ort steht in `location.json` im
Konfigurationsordner der App.

## Tests

```bash
cargo test --workspace                     # Rust-Kern (Historie, Kontext, Suche, Löschen …)
cargo clippy --workspace --all-targets -- -D warnings
npm test                                   # Frontend (Vitest)
npm run test:coverage                      # mit Abdeckungsgrenzen
npm run typecheck
npx playwright install chromium            # einmalig: Browser für die Browser-Tests
npm run test:e2e                           # Layout im Browser (Playwright, Demo-Daten)
```

## Bauen

```bash
npm run tauri build                        # Installer für das aktuelle System
```

Die CI (`.github/workflows/ci.yml`) testet auf Linux, macOS und Windows und baut bei jedem Push
unsignierte Installer (`.deb`/`.AppImage`, `.dmg`, `.msi`/`.exe`) als Artefakte.

### Installieren der CI-Builds (unsigniert)

Die Installer liegen unter *Actions → Lauf → Artifacts*.

- **macOS:** Die `.dmg` ist nur ad-hoc signiert und nicht notarisiert. Nach dem ersten
  Startversuch die App unter *Systemeinstellungen → Datenschutz & Sicherheit* freigeben
  (laut Tauri-Doku auch bei ad-hoc signierten Apps nötig).
- **Windows:** SmartScreen warnt bei unsignierten Installern. Über *Weitere Informationen →
  Trotzdem ausführen* geht es weiter. Das ist Erfahrungswissen und nicht eigens geprüft.
- **Linux:** `.deb` mit `sudo apt install ./Weile_*.deb` installieren, oder das `.AppImage`
  mit `chmod +x` ausführbar machen.

CI-Builds suchen **nicht** nach Updates. Für automatische Updates die Releases aus
`pwoehrl/weile-releases` installieren (nächster Abschnitt).

### Updates veröffentlichen

Releases liegen im öffentlichen Repo `pwoehrl/weile-releases`; der Code bleibt privat. Ein Tag
`vX.Y.Z` startet `.github/workflows/release.yml`: Er baut auf allen drei Systemen, signiert die
Updater-Pakete, lädt alles in einen Release-Entwurf und veröffentlicht ihn erst, wenn alle Builds
fertig sind, zusammen mit der `latest.json`, die installierte Versionen abfragen
(`https://github.com/pwoehrl/weile-releases/releases/latest/download/latest.json`).

**Einmalig einrichten:**

1. Öffentliches Repo `pwoehrl/weile-releases` anlegen, **mit einer README** (ein Release
   braucht mindestens einen Commit).
2. Updater-Schlüssel erzeugen, auf dem eigenen Rechner, mit Passwort:
   ```bash
   npx tauri signer generate -w ~/.tauri/weile.key
   ```
   **Den privaten Schlüssel und das Passwort sicher aufbewahren** (z. B. Passwortmanager). Gehen
   sie verloren, bekommen alle installierten Versionen keine Updates mehr; dann hilft nur, die
   nächste Version von Hand zu installieren.
3. Im Repo `pwoehrl/context` unter *Settings → Secrets and variables → Actions*:
   - Secret `TAURI_SIGNING_PRIVATE_KEY`: Inhalt von `~/.tauri/weile.key`
   - Secret `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`: das Passwort
   - Variable (nicht Secret) `UPDATER_PUBKEY`: Inhalt von `~/.tauri/weile.key.pub`
   - Secret `RELEASE_REPO_TOKEN`: ein *fine-grained* Token (GitHub → Settings → Developer
     settings), Zugriff **nur** auf `pwoehrl/weile-releases`, Berechtigung *Contents: Read and
     write*. Ablaufdatum notieren; läuft es ab, scheitert der nächste Release mit einer Meldung.

**Eine Version veröffentlichen:**

```bash
git tag -a v0.2.0 -m "Was neu ist (erscheint im Release und im Update-Hinweis)"
git push origin v0.2.0
```

Die Versionsnummer kommt nur aus dem Tag (sie wird beim Bauen eingesetzt); `tauri.conf.json`
muss dafür nicht geändert werden. Sie muss höher sein als die zuletzt veröffentlichte. Schlägt
ein Build fehl, bleibt nur ein Entwurf liegen: im Release-Repo löschen, Fehler beheben und eine
neue Version taggen.

**Was beim Update passiert:** Weile speichert, lädt das Paket, prüft die Signatur, installiert
und startet neu. Ändert die neue Version die Datenbank, legt sie vorher ein Backup an.

- **Windows:** Der Installer läuft mit kleinem Fortschrittsfenster und startet Weile danach.
- **macOS:** Das App-Paket wird ersetzt. Ob Gatekeeper bei der nur ad-hoc signierten App nach
  einem Update erneut nachfragt, ist nicht geprüft.
- **Linux:** Das AppImage ersetzt sich selbst. Beim `.deb` fragt das System nach dem Passwort
  (`pkexec`), weil `dpkg` Administratorrechte braucht.

## Aufbau

```
crates/context-core/   Rust-Kern ohne Tauri: Schema/Migrationen, Block-Diff, Historie, Kontext, Suche, Personen
crates/context-mcp/    MCP-Server für KI-Agenten (Werkzeuge, Markdown-Umwandlung, HTTP mit Token)
src-tauri/             Tauri-Hülle: dünne Commands → context-core
src/                   React-Oberfläche
  api/                 Schnittstelle zum Backend (Tauri) + In-Memory-Variante für Browser/Tests
  editor/              BlockNote-Anbindung (einzige Stelle, die BlockNote kennt)
  views/, components/  Timeline, Dokument, Zeitwähler, Zeitachse
docs/                  Architektur, Oberfläche, Spike-Ergebnisse
spikes/                Wegwerf-Experimente (z. B. Block-ID-Verhalten von BlockNote)
```
