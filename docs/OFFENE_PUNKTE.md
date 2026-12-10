# Offene Punkte

Stand: 10.12.2026, nach Phase 4, der systemweiten Schnellnotiz, dem Hintergrundbetrieb (F1),
dem Zugang für KI-Agenten (MCP) und den Personen (ARCHITECTURE.md 6.10). Neu geplant:
Speicherort, Backups und Anhänge (ARCHITECTURE.md 6.11, F21–F23).
Die vier geplanten Phasen (siehe [ARCHITECTURE.md](ARCHITECTURE.md), Abschnitt 10) sind
umgesetzt. Hier steht, was fehlt, was bewusst vereinfacht ist und was nicht geprüft wurde.

## 1. Funktionen (noch nicht umgesetzt)

| # | Punkt | Notizen |
|---|---|---|
| F2 | **Historie pro Block** | Popover an einem einzelnen Block: alle Fassungen, einzeln wiederherstellen. Das Backend speichert `block_versions` schon pro Block, es fehlt nur die Oberfläche. |
| F3 | **Dokumente nebeneinander** | Ein Dokument aus der Seitenleiste neben dem aktuellen öffnen und bearbeiten. |
| F4 | **Ordnerauswahl beim Export** | Derzeit immer in den Download-Ordner (Fallback „Dokumente“, dann Home). Braucht das Tauri-Dialog-Plugin. |
| F5 | **„Gehe zu Datum“ / „Gehe zu gestern“** in der Befehlspalette | Steht im UI-Entwurf (UI.md, Abschnitt 7). |
| F6 | **Gelöschte Blöcke in der Historie sichtbar machen** | Ein früherer Stand markiert nur Blöcke, die gegenüber dem Stand davor neu oder geändert sind. Was danach weggefallen ist, ist nicht hervorgehoben. |
| F7 | **Re-Import des JSON-Exports** | Das Format (Version 1, mit vollständiger Historie) ist dafür ausgelegt, ein Import fehlt aber. Deshalb ist der Export kein Backup. Vorerst nicht bauen: Wiederherstellen läuft über Datenbank-Backups (F21). |
| F9 | **Autostart beim Anmelden** | Ohne Autostart läuft die App nach einem Neustart des Rechners nicht, und die Schnellnotiz wirkt erst nach dem ersten Start. Möglich mit `tauri-plugin-autostart`; Verhalten je Plattform vorher prüfen. |
| F10 | **Eigenes Tray-Symbol für macOS** | Die Menüleiste zeigt derzeit das farbige App-Symbol. Üblich ist ein einfarbiges „Template“-Symbol (`icon_as_template`), das sich hell/dunkel anpasst. |
| F11 | **Vom Handy übertragen** (verschoben) | Widerspricht bisher dem Nicht-Ziel „Mobile/Sync“ (ARCHITECTURE.md 1). Vorher klären: nur Text oder auch Fotos/Sprachnotizen (dafür fehlen Anhänge ganz), welches Handy, welcher Sync-Dienst. Anhänge siehe F23. Die Ankerzeit muss die Aufnahmezeit am Handy sein, nicht die Importzeit. Favorit: Eingangsordner über einen vorhandenen Sync-Dienst (Datei mit Zeitstempel → Dokument). Alternative: context als LocalSend-Empfänger im WLAN (offenes Protokoll, Port 53317). Eigene Handy-App mit Sync erst, wenn beides nicht reicht. |
| F12 | **Name und Logo** (nächster Schritt) | Erst klären: nur Eigengebrauch oder Weitergabe? Davon hängt ab, ob umbenannt wird (Name generisch, Paketkonflikt unter Linux, siehe Abschnitt 3). Vor einer Umbenennung bedenken: Die Kennung `io.github.pwoehrl.context` bestimmt den Datenordner. Logo-Idee: Punkt auf einer Zeitlinie mit Ringen („zeitlich nah“), als SVG, Größen per `tauri icon`, dazu die einfarbige Variante für die macOS-Menüleiste (F10). |
| F13 | **Agenten bearbeiten bestehende Notizen** | Bewusst nicht gebaut (ARCHITECTURE.md 6.9): Der Editor speichert immer seinen ganzen Stand und würde Änderungen des Agenten wieder entfernen. Nötig wären eine Versionsprüfung beim Speichern (z. B. über `updated_at`) und ein Nachladen im offenen Editor bei `documents-changed`. Erst angehen, wenn „nur anlegen“ im Alltag nicht reicht. |
| F14 | **Agenten-Port in der Oberfläche ändern** | Port 47321 ist fest; belegt ihn ein anderes Programm, zeigt die App einen Fehler. Ändern geht derzeit nur über die Einstellung `agentPort` in der Datenbank. |
| F15 | **Personen: fachliches Gültigkeitsdatum** | Der Verlauf kennt nur den Zeitpunkt der Bearbeitung. „Wechselt ab 1.11. in den Vertrieb“, nachträglich eingetragen, wird für Notizen davor falsch zugeordnet. Lösung wäre ein optionales „gilt ab“ je Änderung (bitemporal); erst bauen, wenn es im Alltag stört. |
| F16 | **Personen: Fassung wiederherstellen** | Der Verlauf zeigt Änderungen, ein „Diesen Stand wiederherstellen“ fehlt. |
| F17 | **Personen zusammenführen** | Doppelte Einträge (z. B. nach Import mit abweichender Schreibweise) lassen sich nicht zusammenlegen; Erwähnungen müssten dabei umgehängt werden. |
| F18 | **Firmen umbenennen** | Firma/Abteilung sind Textfelder; „ACME“ und „Acme GmbH“ gelten als zwei Firmen. Ein „bei allen Personen umbenennen“ fehlt. |
| F19 | **Personen-Foto** | vCard-Fotos werden beim Import übergangen; Bilder gibt es in context noch gar nicht. Braucht die Anhänge (F23). |
| F20 | **Agenten ändern Personen** | Wie F13: „Anna ist jetzt im Vertrieb“ kann ein Agent nicht eintragen, nur eine neue Person anlegen. Braucht dieselbe Versionsprüfung und ein Nachladen der offenen Personenseite. |
| F21 | **Automatische Backups mit Wiederherstellung** (zuerst) | ARCHITECTURE.md 6.11. Backup-API oder `VACUUM INTO`, beim Start (älter als 24 h), vor Migrationen und vor einem Umzug; Aufbewahrung 7/4/12; `integrity_check`; Ziel wählbar; Wiederherstellen in der App mit automatischem Test. Offen: wie beim endgültigen Löschen mit Backups umgehen (Daten Dritter). |
| F22 | **Wählbarer Bibliotheksordner** (nach F21) | ARCHITECTURE.md 6.11. Ordner statt Datei; Wahl in `location.json` im Konfigurationsordner; Verschieben über die Backup-API; bei nicht erreichbarem Ort Dialog statt neuer leerer Datenbank; Warnung bei Sync-Ordnern; Sperrdatei gegen zwei Rechner. Vorher Pfad anzeigen mit „Im Finder/Explorer zeigen“ (wenig Aufwand, kann vorab kommen). Auch `context-mcp`-Beispiel und README anpassen. |
| F23 | **Anhänge: Bilder und PDFs** (nach F22) | ARCHITECTURE.md 6.11. Dateien unter `attachments/`, Name = SHA-256, Metadaten in SQLite; kopieren statt verlinken; eigenes Protokoll zur Anzeige; Löschen erst, wenn keine Fassung mehr verweist. Später: Vorschaubilder, PDF-Volltext, Export, MCP. |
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
  Speichern, kein Zusammenfassen, Suche nur in Titel und Textanfang. Das gilt auch für Personen.
- **Personen-Suche** faltet nur gängige Umlaute und Akzente (ä, ö, ü, ß, é, ñ, ø …), nicht alle
  Unicode-Zeichen; das Frontend (Browser-Vorschau) faltet etwas mehr als der Rust-Kern.
- **Suche nach Personen in Notizen** findet den Namen, der beim letzten Speichern bzw. Umbenennen
  galt. Spitzname, Firma usw. der Person machen eine Notiz nicht auffindbar.
- **Papierkorb leeren** löscht Personen einzeln nacheinander (je ein `VACUUM`); bei vielen
  Personen im Papierkorb dauert das.
- **Geburtstag mit zweistelligem Jahr** („6.12.80“): 20JJ, solange das nicht in der Zukunft liegt,
  sonst 19JJ.

## 2a. Personen: nicht geprüft

- **vCard-Austausch mit echten Programmen** (Apple Kontakte, Google Kontakte, Outlook, Android):
  weder Import ihrer Dateien noch Import unserer Datei dort ausprobiert. Geprüft sind nur
  selbst geschriebene Beispiele nach RFC und Apple-Praxis (aus Trainingswissen).
- **Dateiauswahl in der Desktop-App:** Der vCard-Import nutzt ein normales `<input type="file">`.
  Dass das in den WebViews von Tauri (WebKitGTK, WKWebView, WebView2) den Systemdialog öffnet, ist
  Trainingswissen und nicht ausprobiert; nur im Browser (Chromium) geprüft. Falls nicht: auf das
  Dialog-Plugin umstellen (siehe F4).
- **Desktop-App selbst** wurde mit den Personen nicht bedient, nur gebaut; geprüft sind Rust-Kern
  (`cargo test`), Oberfläche mit In-Memory-API (Vitest) und der echte Editor im Browser
  (Playwright: `@`-Erwähnung, Klick auf die Erwähnung, Layout bei 400/680/720 px).
- **Datenschutz:** Personen sind Daten Dritter. Endgültiges Löschen entfernt sie samt Historie
  aus der Datenbank, nicht aber aus Exporten, `.vcf`-Dateien oder Sicherungskopien.

## 2b. Speicherung: Risiken und nicht geprüft

- **Heute keine Sicherung:** Weder automatische Backups noch ein Re-Import (F7, F21). Geht
  `context.db` verloren oder kaputt, sind die Daten weg.
- **Dateikopie als Backup ist unsicher:** Wer `context.db` bei laufender App kopiert, kann eine
  kaputte Kopie bekommen (sqlite.org/howtocorrupt.html 1.2); ohne `-wal` fehlen ggf. die letzten
  Änderungen. Bis F21 da ist: App beenden, dann kopieren.
- **Keine Verschlüsselung:** Notizen, Kontaktdaten Dritter und das MCP-Token (`agentToken`)
  stehen im Klartext in der Datenbank. Bewusst so (ARCHITECTURE.md 6.9, 6.11); setzt
  Festplattenverschlüsselung voraus.
- **SQLite-Version prüfen:** Laut sqlite.org (howtocorrupt.html 8.1, wal.html 11) gab es von 3.7.0
  bis 3.51.2 einen Fehler beim Zurücksetzen der WAL-Datei, behoben in 3.51.3 (auch 3.44.6,
  3.50.7). Welche Version `libsqlite3-sys` 0.40.0 (Feature `bundled`) mitbringt, ist nicht
  nachgesehen.
- **Nicht geprüft:** konkrete Pfade von `app_data_dir` je Betriebssystem, Umleitung von
  „Dokumente“ durch OneDrive, Bild-/Dateiblöcke von BlockNote (alles Trainingswissen).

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
- **Paketname unter Linux kollidiert:** Das `.deb` heißt `context`, unter Ubuntu ist `context`
  aber schon das Textsatzsystem ConTeXt (Version 2023.05…, geprüft mit `apt-cache show context`).
  Möglich sind Paketkonflikte und dass `apt` unsere 0.1.0 als veraltet ersetzt (nicht
  ausprobiert). Zusammen mit der Namensfrage klären (Name ist generisch, ähnliche App
  „Contextly Notes“ für Apple-Geräte).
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

## 4a. Hintergrundbetrieb, Tray, Beenden (F1, umgesetzt)

- **Geprüft unter Linux/X11** (Xvfb, openbox, `stalonetray`, `xdotool`, Debug-Build, Ende-zu-Ende):
  Frage beim ersten Schließen, Verstecken, Schnellnotiz bei verstecktem Fenster, zweites Schließen
  ohne Frage, zweiter Start holt das Fenster (zweiter Prozess endet), Tray-Menü „Neue Notiz“ und
  „Beenden“, `Strg + Q` direkt nach dem Tippen (Text liegt in der Datenbank), Schließen bei
  abgeschalteter Einstellung beendet, Start ohne AppIndicator-Bibliothek (läuft ohne Tray weiter).
  Das `.deb` hängt jetzt von `libayatana-appindicator3-1` ab.
- **Tray unter Linux nur über den XEmbed-Ersatz geprüft** (`stalonetray`). Mit einem echten
  StatusNotifier-Host (KDE, GNOME mit AppIndicator-Erweiterung) nicht geprüft.
- **GNOME ohne AppIndicator-Erweiterung** (z. B. Fedora Workstation laut Red-Hat-Bug 1709401, Stand
  nicht nachgeprüft): kein sichtbares Tray-Symbol. Zurück nur durch erneutes Starten; unter Wayland
  wirkt dort auch das Kürzel nicht, das Weiterlaufen bringt für die Schnellnotiz also nichts.
- **macOS nicht bedient:** eigener ⌘Q-Menüeintrag (ersetzt das vorgegebene „Quit“), Dock-Klick
  (`RunEvent::Reopen`), Menüleisten-Symbol. Nur in der CI gebaut und getestet.
- **macOS: Beenden über das Dock-Menü, Abmelden oder Herunterfahren** geht über `terminate:` und
  wartet nicht auf das Speichern. Bis zu 0,8 s Tipparbeit können dann fehlen (Trainingswissen und
  Quellcode von tao, nicht ausprobiert).
- **Windows nicht bedient:** Linksklick aufs Tray-Symbol, Rechtsklick-Menü. Ob Abmelden oder
  Herunterfahren durch das abgefangene Schließen verzögert wird, ist nicht geprüft.
- **Fehlt unter Linux die AppIndicator-Bibliothek,** steht ein Panic-Stacktrace in der Ausgabe
  (der Panic wird abgefangen, die App läuft weiter). Schöner wäre, vorher zu prüfen, ob die
  Bibliothek ladbar ist.
- **Beenden wartet höchstens 3 s** auf das Speichern; dauert es länger (sehr große Dokumente,
  hängendes Frontend), wird trotzdem beendet.
- **Snap/Flatpak:** Die Einzelinstanz braucht dort zusätzliche D-Bus-Freigaben (Plugin-Doku).
  Derzeit werden keine solchen Pakete gebaut.

## 4b. Zugang für KI-Agenten (MCP)

- **Geprüft:** Unit- und HTTP-Tests in `crates/context-mcp` (Token, Origin, fremder Host,
  Werkzeuge, Schreibsperre); echte App unter Linux/Xvfb (Server startet mit der App, Token wird
  erzeugt, 401 ohne Token, `initialize` mit Token); Claude Code 2.1.340 gegen den Beispielserver
  (`claude mcp list` → verbunden, Agent nutzt `list_notes`/`context_around`, `#privat` bleibt
  verborgen). **Nicht geprüft:** Ein- und Ausschalten über die Oberfläche in der echten App,
  „Neu erzeugen“ (Neustart auf demselben Port, mit bis zu 1 s Wiederholung), das Neuladen der
  Timeline in der echten App, macOS und Windows (nur Linux).
- **Claude Desktop:** Eigene Connectoren werden dort (Trainingswissen, nicht geprüft) von den
  Servern des Anbieters aus verbunden und erreichen `127.0.0.1` nicht. Lokal ginge es über die
  Konfigurationsdatei mit einer stdio-Brücke wie `mcp-remote`. Nicht ausprobiert.
- **Bekannte Berichte zu Claude Code:** In einzelnen Issues wird der `Authorization`-Header nicht
  gesendet oder Claude Code weicht auf OAuth aus. Mit 2.1.340 trat das nicht auf.
- **Datenschutz:** Was ein Agent liest, verlässt den Rechner (Anbieter des Sprachmodells).
  Endgültiges Löschen in context erfasst diese Kopien nicht. `#privat` schützt nur, wenn das Tag
  gesetzt ist; versehentlich ungetaggte Notizen sind sichtbar.
- **Personen über MCP:** Ohne Freigabe der Kontaktdaten sieht ein Agent trotzdem Name, Firma,
  Abteilung, Position und welche (nicht privaten) Notizen eine Person erwähnen. Eine Person, die
  nur in `#privat`-Notizen vorkommt, ist als Person sichtbar, die Notizen nicht. Ein `#privat` für
  Personen gibt es nicht. In Notiztexten selbst stehen Kontaktdaten, wenn man sie hineinschreibt –
  die Freigabe gilt nur für die Felder der Person. Mit echten Agenten (Claude Code) wurden die
  Personen-Werkzeuge nicht ausprobiert, nur mit Unit- und HTTP-Tests.
- **„Parallel bearbeitet“** wirkt bei Notizen, die ein Agent in einem Zug anlegt, wie ein
  Zusammenhang, ist aber nur zeitgleiches Anlegen. Im Agentenlauf hat das Modell das selbst so
  eingeordnet; die Werkzeugbeschreibung erklärt es nicht eigens.
- **Sperre:** Werkzeuge halten den `Mutex` des Stores kurz auf einem Tokio-Thread. Bei sehr großen
  Datenbanken könnte eine Suche die Oberfläche kurz blockieren; nicht gemessen.

## 5. Tests und Qualität

- Frontend-Unit-Tests ersetzen den BlockNote-Editor durch eine Attrappe. Der echte Editor wurde
  nur von Hand im Browser per Playwright geprüft; ein automatischer Ende-zu-Ende-Test (Browser
  oder echte App) fehlt in der CI.
- BlockNote ist vor 1.0 (0.57.1). Bei Updates die ID-Stabilität erneut prüfen, mit dem Spike in
  `spikes/blocknote-ids/`. Die `@blocknote/xl-*`-Pakete (GPL) weiter meiden.
- Stand nach Personen und MCP (09.12.2026): 150 Frontend-Tests, 87 Rust-Tests, 16 Browser-Tests
  (Playwright), lokal unter Linux grün. Die CI auf macOS/Windows lief dafür noch nicht.
