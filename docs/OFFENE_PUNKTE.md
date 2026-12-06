# Offene Punkte

Stand: 06.12.2026, nach Phase 4 und der systemweiten Schnellnotiz. Die vier geplanten Phasen
(siehe [ARCHITECTURE.md](ARCHITECTURE.md), Abschnitt 10) sind umgesetzt. Hier steht, was fehlt,
was bewusst vereinfacht ist und was nicht geprüft wurde.

## 1. Funktionen (noch nicht umgesetzt)

| # | Punkt | Notizen |
|---|---|---|
| F1 | **Tray-Symbol / Weiterlaufen im Hintergrund** | Schließen des Fensters beendet die App, danach wirkt die Schnellnotiz nicht mehr. Empfohlen als Nächstes. Unter Linux braucht es dafür `libayatana-appindicator`, das ist in CI bereits installiert. |
| F2 | **Historie pro Block** | Popover an einem einzelnen Block: alle Fassungen, einzeln wiederherstellen. Das Backend speichert `block_versions` schon pro Block, es fehlt nur die Oberfläche. |
| F3 | **Dokumente nebeneinander** | Ein Dokument aus der Seitenleiste neben dem aktuellen öffnen und bearbeiten. |
| F4 | **Ordnerauswahl beim Export** | Derzeit immer in den Download-Ordner (Fallback „Dokumente“, dann Home). Braucht das Tauri-Dialog-Plugin. |
| F5 | **„Gehe zu Datum“ / „Gehe zu gestern“** in der Befehlspalette | Steht im UI-Entwurf (UI.md, Abschnitt 7). |
| F6 | **Gelöschte Blöcke in der Historie sichtbar machen** | Ein früherer Stand markiert nur Blöcke, die gegenüber dem Stand davor neu oder geändert sind. Was danach weggefallen ist, ist nicht hervorgehoben. |
| F7 | **Re-Import des JSON-Exports** | Das Format (Version 1, mit vollständiger Historie) ist dafür ausgelegt, ein Import fehlt aber. |
| F8 | **Eigenes Schnellnotiz-Fenster** (optional) | Bewusst nicht gebaut: Die Notiz öffnet im Hauptfenster, damit sie sofort ihre Kontext-Seitenleiste hat. Neu entscheiden, falls das im Alltag stört. |

## 2. Bewusste Vereinfachungen / bekannte Schwächen

- **Suche:** Mehrere Wörter müssen im selben Block (oder im Titel) stehen (ARCHITECTURE.md 6.6).
- **Markdown-Export:** BlockNotes `blocksToMarkdownLossy` rückt verschachtelte Kindblöcke nicht
  ein (geprüft mit 0.57.1). Das JSON ist verlustfrei.
- **Export:** Ordner statt ZIP; die Historie ist immer enthalten, nicht abschaltbar.
- **Historie:** Durch das Zusammenfassen von Änderungen innerhalb von 30 s sind Zwischenstände
  in diesem Fenster nicht einzeln abrufbar.
- **Papierkorb:** wird nie automatisch geleert (so entschieden). Endgültiges Löschen betrifft
  keine Sicherungskopien der Datenbankdatei.
- **Navigation:** Wer per „Zurück“ auf ein endgültig gelöschtes Dokument kommt, sieht nur die
  allgemeine Fehlermeldung „Dokument konnte nicht geladen werden“. Hier fehlt ein eigener
  Hinweis.
- **Gelöschtes Dokument:** Die Historie lässt sich öffnen und ein Stand wiederherstellen, obwohl
  das Dokument im Papierkorb liegt. Das sollte gesperrt sein.
- **`Strg/⌘ + K`** wird vor dem Editor abgefangen. Ob BlockNote das Kürzel selbst (z. B. für
  Links) belegt, ist nicht geprüft.
- **In-Memory-API** (Browser-Vorschau und Tests) ist einfacher als der Rust-Kern: ein Stand je
  Speichern, kein Zusammenfassen, Suche nur in Titel und Textanfang.

## 3. Plattformen und Verteilung

- **Installer nicht auf echten Geräten getestet.** Die CI baut `.dmg`, `.msi`/`.exe`, `.deb` und
  `.AppImage`. Gestartet wurde nur die Linux-App (in Xvfb).
- **macOS:** Ad-hoc-Signatur ist konfiguriert (`signingIdentity "-"`), am fertigen `.dmg` aber
  nicht nachgeprüft. Erster Start braucht die Freigabe unter „Datenschutz & Sicherheit“.
- **Signierung für Weitergabe:** Apple Developer ID + Notarisierung, Windows-Code-Signing.
  Kosten und Verfahren vor der Umsetzung prüfen.
- **Windows:** Der Text der SmartScreen-Warnung und wie man sie umgeht, ist nur Erfahrungswissen,
  nicht geprüft.
- **CI-Runner:** `macos-26` ist fest eingetragen und muss umgestellt werden, sobald GitHub ihn
  einstellt (`macos-14` war schon weg).
- **Größe:** Der Editor-Chunk ist rund 1 MB; das Linux-Artefakt (vor allem das AppImage) ist
  119 MiB groß.

## 4. Schnellnotiz (systemweites Kürzel)

- **Linux nur X11**, laut README von `global-hotkey` („Linux (X11 Only)“). Unter Wayland, dem
  Standard aktueller GNOME/KDE-Versionen (Trainingswissen, nicht geprüft), wirkt das Kürzel
  nicht, die App zeigt dann einen Hinweis. Möglicher Weg: das GlobalShortcuts-Portal von
  `xdg-desktop-portal`. Ob es dafür eine nutzbare Rust-Anbindung gibt, ist nicht geprüft.
- **Nur geprüft unter X11** (Xvfb + `xdotool`, Ende-zu-Ende). Unter macOS und Windows ist die
  App gebaut und getestet, das Kürzel aber nicht von Hand ausgelöst.
- **macOS:** ⌘⌥N ist im Finder vermutlich „Neuer intelligenter Ordner“ (nicht geprüft). Bei
  Bedarf das Kürzel ändern.
- **Windows:** Die Sperre gegen „Fenster stiehlt Fokus“ kann verhindern, dass die App nach vorn
  kommt. Dann blinkt sie nur in der Taskleiste. Nicht geprüft.

## 5. Tests und Qualität

- Frontend-Unit-Tests ersetzen den BlockNote-Editor durch eine Attrappe. Der echte Editor wurde
  nur von Hand im Browser per Playwright geprüft; ein automatischer Ende-zu-Ende-Test (Browser
  oder echte App) fehlt in der CI.
- BlockNote ist vor 1.0 (0.57.1). Bei Updates die ID-Stabilität erneut prüfen, mit dem Spike in
  `spikes/blocknote-ids/`. Die `@blocknote/xl-*`-Pakete (GPL) weiter meiden.
- Stand bei Abschluss: 98 Frontend-Tests, 41 Rust-Tests, CI auf Linux/macOS/Windows grün.
