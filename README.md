# context

Desktop-App für Notizen, bei der der **Zeitpunkt** der Bezugspunkt ist: Dokumente hängen an einer
Ankerzeit, die Timeline ist die Startansicht, und jedes Dokument zeigt, was zeitlich drumherum
passiert ist. Jeder Block hat eine eigene Versionsgeschichte.

Stack: **Tauri 2 · Rust · SQLite · React + TypeScript · BlockNote**.
Hintergrund und Entscheidungen: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md),
[docs/UI.md](docs/UI.md). Was noch fehlt oder ungeprüft ist:
[docs/OFFENE_PUNKTE.md](docs/OFFENE_PUNKTE.md).

## Stand (Phase 4 + Schnellnotiz + Hintergrundbetrieb + Aufgaben + Nebeneinander + Block-Historie)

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
- Export in einen wählbaren Ordner (Systemdialog, merkt sich die Wahl): `json/` (verlustfrei, mit Historie) und `markdown/` (mit
  YAML-Frontmatter und Obsidian-Links).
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
- Weiterlaufen im Hintergrund: Schließen versteckt das Fenster (abschaltbar, beim ersten Mal wird
  gefragt). Tray-Symbol mit „context öffnen“, „Neue Notiz“, „Beenden“; Beenden auch mit
  `Strg/⌘ + Q`. Ein zweiter Start holt das laufende Fenster nach vorn.

## Entwickeln

Voraussetzungen: Rust (stable), Node.js 22, unter Linux zusätzlich
`libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev`.

```bash
npm install
npm run tauri dev        # Desktop-App mit Hot Reload
npm run dev              # nur Oberfläche im Browser, mit Beispieldaten im Speicher (ohne Rust)
```

Die Datenbank liegt im App-Datenverzeichnis des Systems (`context.db`).

## Tests

```bash
cargo test --workspace                     # Rust-Kern (Historie, Kontext, Suche, Löschen …)
cargo clippy --workspace --all-targets -- -D warnings
npm test                                   # Frontend (Vitest)
npm run test:coverage                      # mit Abdeckungsgrenzen
npm run typecheck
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
- **Linux:** `.deb` mit `sudo apt install ./context_*.deb` installieren, oder das `.AppImage`
  mit `chmod +x` ausführbar machen.

## Aufbau

```
crates/context-core/   Rust-Kern ohne Tauri: Schema/Migrationen, Block-Diff, Historie, Kontext, Suche
src-tauri/             Tauri-Hülle: dünne Commands → context-core
src/                   React-Oberfläche
  api/                 Schnittstelle zum Backend (Tauri) + In-Memory-Variante für Browser/Tests
  editor/              BlockNote-Anbindung (einzige Stelle, die BlockNote kennt)
  views/, components/  Timeline, Dokument, Zeitwähler, Zeitachse
docs/                  Architektur, Oberfläche, Spike-Ergebnisse
spikes/                Wegwerf-Experimente (z. B. Block-ID-Verhalten von BlockNote)
```
