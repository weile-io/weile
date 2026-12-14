# Offene Punkte

Stand: 13.12.2026, nach Phase 4, der systemweiten Schnellnotiz, dem Hintergrundbetrieb (F1),
dem Zugang für KI-Agenten (MCP), den Personen (ARCHITECTURE.md 6.10), dem UI-Umbau sowie der
Aufgabenansicht mit Fälligkeiten (F13), Erinnerungen (F14), Autostart (F9), Aufgaben an
Dokumentkarten (F15), Dokumenten nebeneinander (F3), der Historie pro Block (F2), entfernten Blöcken
in der Historie (F6), „Gehe zu Datum“ (F5) und der Ordnerauswahl beim Export (F4). Neu geplant:
Speicherort, Backups und Anhänge (ARCHITECTURE.md 6.11, F21–F23). Einstellungen als eigene
Seite (UI.md 7d), dabei der Agenten-Port in der Oberfläche (bisher offener Punkt „Agenten-Port in der
Oberfläche ändern“).
Die vier geplanten Phasen (siehe [ARCHITECTURE.md](ARCHITECTURE.md), Abschnitt 10) sind
umgesetzt. Hier steht, was fehlt, was bewusst vereinfacht ist und was nicht geprüft wurde.

## 1. Funktionen (noch nicht umgesetzt)

| # | Punkt | Notizen |
|---|---|---|
| F7 | **Re-Import des JSON-Exports** | Das Format (Version 1, mit vollständiger Historie) ist dafür ausgelegt, ein Import fehlt aber. Deshalb ist der Export kein Backup. Vorerst nicht bauen: Wiederherstellen läuft über Datenbank-Backups (F21). |
| F11 | **Vom Handy übertragen** (verschoben) | Widerspricht bisher dem Nicht-Ziel „Mobile/Sync“ (ARCHITECTURE.md 1). Vorher klären: nur Text oder auch Fotos/Sprachnotizen (dafür fehlen Anhänge ganz), welches Handy, welcher Sync-Dienst. Anhänge siehe F23. Die Ankerzeit muss die Aufnahmezeit am Handy sein, nicht die Importzeit. Favorit: Eingangsordner über einen vorhandenen Sync-Dienst (Datei mit Zeitstempel → Dokument). Alternative: Weile als LocalSend-Empfänger im WLAN (offenes Protokoll, Port 53317). Eigene Handy-App mit Sync erst, wenn beides nicht reicht. |
| F24 | **Englische Oberfläche** | Folge der internationalen Weitergabe (F12). Alle Texte sind bisher deutsch und stehen direkt im Code; nötig wären Übersetzungsdateien, Sprachwahl nach System, BlockNote-Wörterbuch `en`, englische Datumserkennung („yesterday 3pm“) neben der deutschen. |
| F13 | **Agenten bearbeiten bestehende Notizen** | Bewusst nicht gebaut (ARCHITECTURE.md 6.9): Der Editor speichert immer seinen ganzen Stand und würde Änderungen des Agenten wieder entfernen. Nötig wären eine Versionsprüfung beim Speichern (z. B. über `updated_at`) und ein Nachladen im offenen Editor bei `documents-changed`. Erst angehen, wenn „nur anlegen“ im Alltag nicht reicht. |
| F15 | **Personen: fachliches Gültigkeitsdatum** | Der Verlauf kennt nur den Zeitpunkt der Bearbeitung. „Wechselt ab 1.11. in den Vertrieb“, nachträglich eingetragen, wird für Notizen davor falsch zugeordnet. Lösung wäre ein optionales „gilt ab“ je Änderung (bitemporal); erst bauen, wenn es im Alltag stört. |
| F16 | **Personen: Fassung wiederherstellen** | Der Verlauf zeigt Änderungen, ein „Diesen Stand wiederherstellen“ fehlt. |
| F17 | **Personen zusammenführen** | Doppelte Einträge (z. B. nach Import mit abweichender Schreibweise) lassen sich nicht zusammenlegen; Erwähnungen müssten dabei umgehängt werden. |
| F18 | **Firmen umbenennen** | Firma/Abteilung sind Textfelder; „ACME“ und „Acme GmbH“ gelten als zwei Firmen. Ein „bei allen Personen umbenennen“ fehlt. |
| F19 | **Personen-Foto** | vCard-Fotos werden beim Import übergangen; Bilder gibt es in Weile noch gar nicht. Braucht die Anhänge (F23). |
| F20 | **Agenten ändern Personen** | Wie F13: „Anna ist jetzt im Vertrieb“ kann ein Agent nicht eintragen, nur eine neue Person anlegen. Braucht dieselbe Versionsprüfung und ein Nachladen der offenen Personenseite. |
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
- **Navigation:** Wer per „Zurück“ auf ein endgültig gelöschtes Dokument kommt, sieht den
  Hinweis „wurde endgültig gelöscht“. Der Eintrag bleibt aber im Zurück-Verlauf; er wird nicht
  übersprungen.
- **Gelöschtes Dokument:** Die Historie lässt sich ansehen, einen Stand wiederherstellen kann man
  erst nach dem Zurückholen aus dem Papierkorb (der Kern lehnt das Speichern ohnehin ab).
- **`Strg/⌘ + K`** wird vor dem Editor abgefangen. Ob BlockNote das Kürzel selbst (z. B. für
  Links) belegt, ist nicht geprüft.
- **Aufgaben:** „Stand wiederherstellen“ in der Historie setzt auch Haken zurück (folgerichtig,
  weil die Aufgabe ein Block ist, kann aber überraschen). Aufgaben in Dokumenten im Papierkorb
  sind ausgeblendet. Ohne Kürzel: die Ansicht ist nur über Kopfleiste und Palette erreichbar.
- **Aufgaben, Abhaken bei offenem Dokument:** derzeit kein Problem, weil die Aufgabenliste und
  ein Dokument nie gleichzeitig offen sind (die Liste wartet beim Öffnen auf ausstehende
  Speichervorgänge). Auch F3 ändert daran nichts: Neben einem Dokument steht nur ein Dokument,
  nie die Aufgabenliste. Käme die Liste einmal als Spalte dazu, müsste ein Abhaken von außen den
  offenen Editor aktualisieren, sonst überschreibt dessen nächstes Speichern den Haken.
- **Ordnerauswahl beim Export** (F4, umgesetzt):
  - Es wird jedes Mal gefragt; einen „ohne Rückfrage in den letzten Ordner“-Export gibt es nicht.
    Der Dialog beginnt aber dort.
  - Geprüft unter Linux (Xvfb, GTK-Dialog des Systems, per `xdotool` bedient): Wahl, Export in
    den gewählten Ordner, zweiter Dialog beginnt dort, Abbrechen. macOS und Windows nicht
    geprüft. Der Dialog folgt der Systemsprache (im Test Englisch).
  - In der Browser-Vorschau gibt es keinen Dialog; der Export wird dort wie bisher nur simuliert.
- **Gehe zu Datum** (F5, umgesetzt):
  - Die Datumserkennung ist selbst geschrieben und deckt die üblichen Muster ab: „gestern“,
    „Mo“, „letzten Montag“, „letzte Woche“, „3.11.“, „3. November 2025“, „vor 2 Wochen“.
    Nicht erkannt werden z. B. „Anfang Dezember“, „Weihnachten“ oder ein Monat allein
    („November“).
  - Ohne Jahr meint „3.11.“ immer dieses Jahr, auch wenn der Tag in der Zukunft liegt.
  - Eine bloße Zahl wird nie als Ziel vorgeschlagen, damit Suchen wie „2026“ nicht als Uhrzeit
    gelesen werden.
  - Die Zeitachse am Rand springt bei Klick weiterhin nicht, sie legt dort ein Dokument an (so seit
    Phase 1). Der UI-Entwurf sah Springen vor.
- **Entfernte Blöcke in der Historie** (F6, umgesetzt):
  - Sichtbar nur bei früheren Ständen. Der letzte Punkt des Reglers ist der bearbeitbare Editor;
    was im allerletzten Schritt entfernt wurde, sieht man daher erst über die Historie pro Block
    oder nach einer weiteren Änderung.
  - Ein entfernter Block steht hinter seinem letzten noch vorhandenen Vorgänger. Wurde dieser
    Vorgänger zugleich verschoben, landet der entfernte Block am Anfang seiner Liste: Er ist
    sichtbar, aber nicht unbedingt an der genauen alten Stelle.
  - Markierung nur über Farbe und Durchstreichen (wie bei „geändert“); Screenreader erfahren nur die
    Anzahl über die Statuszeile, nicht welcher Block es ist.
  - Erstes Speichern von Demodaten (Browser-Vorschau) markiert alle Blöcke als geändert, weil der
    Editor fehlende Standard-Eigenschaften ergänzt. Echte Dokumente speichert immer der Editor.
- **Historie pro Block** (F2, umgesetzt):
  - Nur für Blöcke, die noch im Dokument stehen. Ein gelöschter Block hat keinen Platz mehr im
    Editor, an dem man die Uhr anklicken könnte; dafür bleibt die Historie des ganzen Dokuments.
    Im Zeitschieberegler sind sie aber sichtbar (F6), und „Diesen Stand wiederherstellen“ auf dem
    Stand davor holt sie zurück (setzt dabei aber das ganze Dokument auf diesen Stand).
  - Der Diff vergleicht nur den lesbaren Text. Reine Formatänderungen (fett, Farbe) erscheinen als
    Fassung ohne markierte Wörter; ein Wechsel des Blocktyps wird angezeigt.
  - Wiederherstellen lädt den Editor neu: Rückgängig (`Strg/⌘ + Z`) greift danach nicht mehr, und
    die Cursorposition springt an das Ende des Blocks. Zurück geht es über eine weitere Fassung.
  - Ein Dokument im Papierkorb bietet die Uhr nicht an (der Editor ist schreibgeschützt).
  - Geprüft mit Rust- und Komponententests sowie in der Browser-Vorschau mit dem echten
    BlockNote-Seitenmenü. In der Vorschau fasst die In-Memory-API nicht zusammen, dort ist jedes
    Speichern eine Fassung. Im Desktop-Fenster nicht gesondert geprüft.
- **Dokumente nebeneinander** (F3, umgesetzt):
  - Während zwei Dokumente offen sind, fehlt die Kontext-Seitenleiste. Ein anderes zweites
    Dokument wählt man über die Befehlspalette (`Strg/⌘ + Enter`) oder nach dem Schließen
    der zweiten Spalte.
  - Dokument-Links in der zweiten Spalte öffnen im Hauptdokument, nicht in der Spalte selbst.
  - Nur ein zweites Dokument, keine frei einstellbare Spaltenbreite (fest 50/50).
  - Geprüft mit Komponententests und in der Browser-Vorschau (Tippen in der zweiten Spalte
    wird gespeichert, Tauschen lädt den gespeicherten Stand). Im Desktop-Fenster (WebKitGTK)
    nicht gesondert geprüft. Das Layout nutzt CSS `:has()`, das WebKit seit Safari 15.4 kann.
- **Fälligkeit:** Der Status eines Chips (überfällig/heute), die Abzeichen an Dokumentkarten und
  die Gruppen der Aufgabenansicht werden jede Minute neu berechnet (gemeinsamer Takt,
  `src/lib/clock.ts`), stimmen also auch, wenn die App über Mitternacht offen bleibt. Ganztägige
  Fälligkeiten hängen am Tagesbeginn der Zone, in der sie gesetzt wurden; nach einer Reise in
  eine andere Zone kann der Tag um eins verrutscht angezeigt werden. Es gibt keine
  Wiederholungen.
- **Erinnerungen** (F14, umgesetzt):
  - Nur solange die App läuft. Mit Autostart (F9, abschaltbar, Standard aus) ab der Anmeldung;
    ohne ihn erst, wenn Weile geöffnet wird, dann kommen die verpassten als eine
    Sammelmeldung.
  - Kein „Später erinnern“: Eine verschickte Erinnerung kommt nicht wieder, außer die
    Fälligkeit wird geändert.
  - Geprüft nur unter Linux, mit einem nachgebauten Benachrichtigungsdienst unter Xvfb: Die
    Meldung kommt einmal, der Klick öffnet die Aufgabenansicht. Unter Linux ist der Absender der
    Name der Programmdatei (`notify-rust`, vom Plugin nicht überschrieben); seit 13.12.2026 heißt
    sie `weile` statt `context-app`. Die Meldung selbst mit dem neuen Namen ist nicht erneut
    ausgelöst worden.
  - **macOS** nicht geprüft. Laut Plugin-Quelltext fragt das Plugin auf dem Desktop nicht nach
    einer Erlaubnis; in der Entwicklungsversion erscheinen Meldungen als „Terminal“. Ob macOS
    Meldungen einer nur ad-hoc signierten App zeigt, ist offen; dafür gibt es die
    „Probemeldung“.
  - **Windows** nicht geprüft. Laut Plugin-Quelltext wird ein Klick nur gemeldet, solange die
    Meldung auf dem Bildschirm ist, nicht mehr aus dem Info-Center; die App-Kennung wird nur bei
    der installierten App gesetzt (nicht bei `tauri dev`).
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

- **Backups (F21):** Sichern, Prüfen,
  Aufbewahrung, Wiederherstellen und das Backup vor Migrationen haben Rust-Tests; die Oberfläche
  hat Komponententests. **Geprüft (14.12.2026, Linux/Xvfb, Debug-Build, per `xdotool` bedient):**
  „Jetzt sichern“, Wiederherstellen über „…“ → Backups mit Bestätigung, Neuladen der Oberfläche
  (Timeline zeigt den alten Stand, später angelegte Notiz ist weg, Suche findet sie nicht mehr),
  Backup „vor Wiederherstellung“ wird angelegt und lässt sich seinerseits zurückspielen
  (Rückgängig), `integrity_check` danach `ok`, Stand bleibt nach Beenden und Neustart.
  **Behobener Fehler (14.12.2026):** Ein offenes Notizfenster wurde beim Wiederherstellen nicht
  neu geladen; tippte man dort, speicherte sein Editor den ganzen alten Stand und machte das
  Wiederherstellen für diese Notiz still rückgängig. Jetzt schließt die App vor dem
  Wiederherstellen alle Notizfenster und wartet, bis sie gespeichert haben (höchstens 5 s, sonst
  Abbruch mit Hinweis, nichts geändert). Was sie noch speichern, steht im Backup „vor
  Wiederherstellung“. Geprüft in der echten App: im Notizfenster getippt und sofort
  wiederhergestellt → Fenster zu, Wiederherstellung bleibt, der getippte Text steckt im Backup
  davor. Dasselbe gilt beim Verschieben und Wechseln der Bibliothek (nur mit Rust-Tests
  geprüft, nicht in der echten App). Ein Notizfenster, das von selbst nicht zugeht (hängendes
  Frontend), wurde nicht ausprobiert.
  **Nicht geprüft:** Ordnerdialog für den Zielordner in der echten App, Zurückholen von
  Anhängen in der echten App, die stündliche Prüfung über Tage, die
  Fehlermeldung mit Beenden, wenn das Backup vor einer Migration scheitert. Ein Backup im selben
  Ordner wie die Datenbank schützt nicht vor Plattenausfall. Anhänge (F23) werden bei jedem Backup
  nach `<Backup-Ordner>/attachments/` gespiegelt und beim Wiederherstellen zurückgeholt.
- **Anhänge (F23):** Kern (Ablage, Doppeltes, Aufräumen, Backups, EXIF) und Oberfläche (Reinziehen
  in Timeline und Notiz, Blöcke) haben Tests; im Browser mit Chrome per Skript reingezogen: Bild,
  PDF, Text und Dateikarte werden angezeigt. **Nicht geprüft:** Reinziehen aus dem Finder/Explorer
  in der echten App (WKWebView, WebView2, WebKitGTK), PDF-Anzeige außerhalb von Chrome (unter
  Linux/WebKitGTK vermutlich keine eingebettete PDF-Ansicht), HEIC-Bilder, Spulen in Videos über
  das eigene Protokoll, „Öffnen“ im zugehörigen Programm, Dateien nahe 512 MB. Der Export kopiert
  die Dateien, auf die JSON (auch frühere Fassungen) oder Markdown verweisen, nach `anhaenge/` und
  verlinkt sie im Markdown relativ; Anhänge nur aus Dokumenten im Papierkorb bleiben draußen.
  Geprüft mit Rust- und Komponententests, nicht in der echten App. Gespiegelte Anhänge im Backup-Ordner werden nie aufgeräumt.
- **Bibliotheksordner (F22):** Kopieren, Prüfen, Aufräumen, Sperre und Sync-Erkennung haben
  Rust-Tests, die Ansicht Komponententests. **Geprüft (13.12.2026, macOS):** Verschieben in der
  echten App (Ordnerdialog, Kopie, Weiterarbeiten am neuen Ort). **Nicht geprüft:** „Andere
  Bibliothek öffnen“ und „Bibliothek im Standardordner öffnen“, „Alten Ordner löschen“, MCP nach dem
  Wechsel, die Start-Dialoge bei nicht erreichbarem Ort und fremder Sperre, Netzwerkfreigaben,
  Windows/Linux. Die Sperre schützt nur,
  wenn beide Rechner den Ordner sehen; sie wird nicht laufend erneuert. Sync-Ordner erkennt die App
  nur an bekannten Namen.
- **Notizfenster:** Komponententests für Öffnen, Nach-vorn-Holen, Links ins Hauptfenster und
  Verwerfen beim Schließen. **Nicht geprüft:** mehrere Fenster in der echten App unter Windows und
  Linux; Tastenkürzel im Notizfenster (Strg/⌘+K, Esc) haben dort keine Wirkung. Beim
  Wiederherstellen eines Backups und beim Wechsel der Bibliothek werden alle Notizfenster
  geschlossen (siehe Backups).
- **Kein Re-Import des JSON-Exports** (F7); wiederhergestellt wird über die Backups.
- **Keine Verschlüsselung:** Notizen, Kontaktdaten Dritter und das MCP-Token (`agentToken`)
  stehen im Klartext in der Datenbank. Bewusst so (ARCHITECTURE.md 6.9, 6.11); setzt
  Festplattenverschlüsselung voraus.
- **SQLite-Version (geprüft 13.12.2026):** Laut sqlite.org (howtocorrupt.html 8.1, wal.html 11)
  gab es von 3.7.0 bis 3.51.2 einen Fehler beim Zurücksetzen der WAL-Datei, behoben in 3.51.3.
  `libsqlite3-sys` 0.40.0 (Feature `bundled`) bringt laut seinem `sqlite3.h` SQLite 3.54.1 mit,
  ist also nicht betroffen. Bei einem Update der Crate erneut nachsehen.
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
- **Paketname unter Linux:** Früher hieß das `.deb` `context` und kollidierte mit dem
  Textsatzsystem ConTeXt. Seit der Umbenennung (F12) heißt es nach dem Produktnamen `weile`; ein
  Debian-Paket dieses Namens gibt es nicht (geprüft auf sources.debian.org, 13.12.2026). Das neue
  Paket wurde noch nicht gebaut.
- **Kennung `io.weile.desktop`** (14.12.2026, ARCHITECTURE.md 6.13): Die Übernahme der Bibliothek
  von `io.github.pwoehrl.weile` bzw. `io.github.pwoehrl.context` ist nur durch die Unit-Tests von
  `adopt_previous_app` abgedeckt, nicht in der echten App mit vorhandenen Ordnern geprüft. Ob
  Herausgeber und Homepage im `.deb`/Windows-Installer richtig ankommen, ebenfalls ungeprüft.
  Die alten Ordner bleiben liegen (es wird nichts gelöscht).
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
- **Fehlt unter Linux die AppIndicator-Bibliothek,** prüft die App das vorher (dieselben vier
  Dateinamen wie `libappindicator-sys` 0.10.0) und meldet nur eine Zeile; der Panic bleibt als
  Rückfallebene abgefangen. Geprüft unter Xvfb mit und ohne installiertes Paket.
- **Beenden wartet höchstens 3 s** auf das Speichern; dauert es länger (sehr große Dokumente,
  hängendes Frontend), wird trotzdem beendet.
- **Snap/Flatpak:** Die Einzelinstanz braucht dort zusätzliche D-Bus-Freigaben (Plugin-Doku).
  Derzeit werden keine solchen Pakete gebaut.

## 4b. Zugang für KI-Agenten (MCP)

- **Geprüft:** Unit- und HTTP-Tests in `crates/weile-mcp` (Token, Origin, fremder Host,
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
  Endgültiges Löschen in Weile erfasst diese Kopien nicht. `#privat` schützt nur, wenn das Tag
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
## 4c. Autostart (F9, umgesetzt)

- Standard **aus**; einschalten in den Einstellungen (`Strg/⌘ + ,`). Der Eintrag liegt beim
  Betriebssystem (`tauri-plugin-autostart` 2.7.0): Linux `~/.config/autostart/Weile.desktop`,
  macOS ein LaunchAgent, Windows Registry (Run-Schlüssel); benannt nach dem Produktnamen
  (`package_info().name`), nicht nach der Programmdatei.
- Beim Autostart läuft die App mit `--autostart` und bleibt versteckt (Fenster in
  `tauri.conf.json` unsichtbar angelegt, beim normalen Start in `setup` gezeigt).
- Bei jedem Start (nicht in der Entwicklungsversion) wird ein vorhandener Eintrag neu
  geschrieben, damit er auf die aktuelle Programmdatei zeigt, z. B. nach Verschieben eines
  AppImage. Folge: Sind zwei Kopien installiert (etwa AppImage und `.deb`), gewinnt die zuletzt
  gestartete.
- **Geprüft** unter Linux mit Xvfb: Ein veralteter Eintrag wird auf die aktuelle Programmdatei
  mit `--autostart` umgeschrieben; Start mit `--autostart` zeigt kein Fenster; ein zweiter
  Start holt das versteckte Fenster nach vorn. Nicht geprüft: das Tray-Symbol nach verstecktem
  Start (Xvfb hat keinen Tray-Bereich) und echtes Anmelden an einer Desktop-Sitzung.
- **macOS und Windows nicht geprüft.** Aus Erfahrung, nicht geprüft: Neuere macOS-Versionen
  melden beim Anlegen eines LaunchAgents „Hintergrundobjekt hinzugefügt“.
- **Deinstallieren entfernt den Eintrag nicht** (das Plugin hat dafür keinen Haken, die
  Installer kennen den Eintrag nicht). Vorher Autostart abschalten, sonst bleibt ein Eintrag
  auf eine fehlende Programmdatei zurück.
- Der Eintrag heißt seit der Umbenennung „Weile“. Ein Autostart-Eintrag der früheren App
  „context“ bleibt liegen und muss von Hand entfernt werden (Autostart vorher abschalten).

## 5. Tests und Qualität

- Frontend-Unit-Tests ersetzen den BlockNote-Editor durch eine Attrappe. Der echte Editor wurde
  nur von Hand im Browser per Playwright geprüft; ein automatischer Ende-zu-Ende-Test (Browser
  oder echte App) fehlt in der CI.
- BlockNote ist vor 1.0 (0.57.1). Bei Updates die ID-Stabilität erneut prüfen, mit dem Spike in
  `spikes/blocknote-ids/`. Die `@blocknote/xl-*`-Pakete (GPL) weiter meiden.
- Stand 13.12.2026: 304 Frontend-Tests, 19 Browser-Tests (Playwright) und 142 Rust-Tests des
  ganzen Workspaces (inkl. `src-tauri`, `clippy` und `fmt` wie in der CI) lokal unter Linux grün.
- **Die CI lief seit dem 9.12.2026 nicht:** GitHub startete die Jobs wegen eines
  Abrechnungsproblems des Kontos nicht (rote Läufe ohne Testausgabe). Alles seit dem letzten
  grünen Lauf (7.12.) ist unter macOS und Windows weder getestet noch gebaut. Die CI baut jetzt
  mit `--locked`, damit eine veraltete `Cargo.lock` auffällt statt still ergänzt zu werden.
