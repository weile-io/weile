# Weile – Oberfläche & Interaktion (Entwurf v0.1)

Ergänzt [ARCHITECTURE.md](ARCHITECTURE.md). Hält die Entscheidungen zur Oberfläche fest.

Klickbarer Entwurf (Attrappe mit Beispieldaten, vom Auftraggeber als passend bestätigt):
<https://claude.ai/artifact/QK6raiqYPRZHpVD65vmJJn> (privat, nur für den Eigentümer sichtbar).

## 1. Grundlayout

Zwei Ansichten:

- **Startansicht = Timeline** (volle Breite).
- **Dokumentansicht = Editor + Kontext-Seitenleiste** (rechts). Zurück zur Timeline über einen
  Zurück-Pfeil oder `Esc` (wenn der Editor nicht gerade ein Menü offen hat).

```
Startansicht:                      Dokument offen:
┌──────────────────────────────┐   ┌──────────────────────┬──────────┐
│  [+ Neu]           Suche     │   │ ← Timeline           │ Kontext  │
│ ┃ Heute · Sa 6. Dez          │   │ Titel                │          │
│ ┃  14:32 Architektur context │   │ Editor …             │          │
│ ┃  11:05 Telefonat Verein    │   │                      │          │
│ ┊  — 3 Tage —                │   │                      │          │
└──────────────────────────────┘   └──────────────────────┴──────────┘
```

## 2. Timeline (Startansicht)

- **Liste nach Tagen gruppiert** (Uhrzeit, Titel bzw. Ankerzeit, Tags, Textanfang) als
  Hauptdarstellung.
- **Schmale, maßstabsgetreue Zeitachse am linken Rand:** zeigt die Dichte. Tagesnummern stehen in
  der Tagesmitte, feine Striche markieren die Tagesgrenzen; bei langen Zeiträumen wird nur jeder
  n-te Tag beschriftet. Ein Band zeigt, welcher Zeitraum in der Liste gerade zu sehen ist; die
  Jetzt-Markierung steht als Dreieck neben der Linie. Klick legt ein Dokument zu diesem Zeitpunkt an
  (Springen per Klick/Ziehen noch offen). Große Lücken werden in der Liste als „— 3 Tage —“
  zusammengefasst.
- Einträge ohne Titel zeigen den Textanfang an Stelle des Titels. Tags stehen als Chips, nicht
  zusätzlich im Textanfang (außer in Suchergebnissen).
- Kalenderraster (Woche/Monat) evtl. später als zusätzliche Ansicht.

## 2a. Kopfleiste (Umbau 13.12.2026)

- Links Reiter **Timeline**, **Aufgaben** und **Personen** (der aktive ist hervorgehoben; im Dokument gilt
  Timeline, auf einer Personenseite Personen), rechts „Suchen … ⌘K“ (nicht auf der Timeline, die hat
  ein eigenes Suchfeld), ein **„…“-Menü** mit Papierkorb, Backups, Speicherort, „Alles exportieren“, „Einstellungen“
  und „Tastenkürzel“, dann „+ Neu“. Die früheren Knöpfe „← Timeline“/„← Personen“ entfallen.
- Im Dokumentkopf: „Historie“ und ein „…“-Menü mit „In den Papierkorb“.

## 3. Neues Dokument

- **Werkzeugleiste über der Notiz** (13.12.2026): links „← Zurück“ (vorige Ansicht, wie
  `Strg/⌘ + [`), rechts der Speicherstatus („Gespeichert ✓“ / „Speichern“ / „Speichert …“ /
  „Nicht gespeichert – erneut versuchen“; Klick oder `Strg/⌘ + S` speichert sofort, sonst
  speichert Weile automatisch), „Historie“, „In neuem Fenster öffnen“, „…“ und „✕ Schließen“
  (Hauptfenster: zur Timeline; Notizfenster: Fenster zu). In schmalen Fenstern nur Symbole.

- **„+ Neu“** in der Startansicht und **`Cmd/Ctrl+N`** überall: neues Dokument, Ankerzeit = jetzt,
  Cursor sofort **im Editor** (Titel optional).
- **Leere Notizen verschwinden wieder** (13.12.2026): Wer eine neue Notiz ohne Eingabe verlässt,
  hinterlässt nichts – sie wird spurlos gelöscht und aus „Zurück“ genommen. Gilt nur, wenn sie
  **nie** Inhalt hatte (kein Titel, kein Text, kein Tag/Link, kein Anhang, auch in keiner früheren
  Fassung); leere Absätze, Listenpunkte oder eine geänderte Ankerzeit zählen nicht als Inhalt. Eine
  bewusst leer geräumte Notiz bleibt mit ihrer Historie. Beim Start räumt die App solche Notizen
  auf, falls sie zuvor mit offener leerer Notiz beendet wurde oder abgestürzt ist.
- **Klick auf eine Stelle der Zeitachse/Timeline**: neues Dokument mit genau dieser Ankerzeit
  (für nachträglich erfasste Termine).
- **Systemweite Schnellnotiz (umgesetzt):** `Strg/⌘ + Alt + N` (änderbar in der
  Tastenkürzel-Übersicht, per Aufzeichnen) holt das Hauptfenster nach vorn und legt ein Dokument
  mit dem **Zeitpunkt des Tastendrucks** an; der Cursor steht im Editor. Abweichung vom Entwurf:
  kein eigenes Schnellnotiz-Fenster, sondern das normale Dokument im Hauptfenster – so hat die
  Notiz sofort ihre Kontext-Seitenleiste.
  - Wirkt, **solange die App läuft**: auch minimiert und nach dem Schließen des Fensters, weil die
    App dann im Hintergrund weiterläuft (siehe Abschnitt 3a).
  - **Linux nur X11:** das Plugin (`global-hotkey`) unterstützt laut README „Linux (X11 Only)“;
    unter Wayland zeigt die Übersicht einen Hinweis. Ist die Kombination von einem anderen
    Programm belegt, wird der Fehler dort angezeigt und das alte Kürzel bleibt aktiv.
  - Geprüft: unter X11 (Xvfb + `xdotool`) Ende-zu-Ende; macOS/Windows nur gebaut, nicht bedient.

## 3a. Hintergrund, Tray und Beenden

Entschieden am 06.12.2026, für alle drei Plattformen gleich:

- **Schließen versteckt nur das Fenster**, die App läuft weiter (Standard). Abschaltbar in den
  Einstellungen `Strg/⌘ + ,` („Beim Schließen des Fensters im Hintergrund weiterlaufen“).
- **Beim ersten Schließen** bleibt das Fenster offen und fragt einmal: „Im Hintergrund
  weiterlaufen“ (vorausgewählt), „Beenden“ (schaltet die Einstellung aus) oder „Abbrechen“.
  Keine System-Benachrichtigung, also kein zusätzliches Plugin.
- **Zurückholen:** Tray-Symbol (Windows: Linksklick; überall: Menü „Weile öffnen“), unter macOS
  zusätzlich das Dock-Symbol, und überall erneutes Starten der App (es läuft nur eine Instanz).
- **Tray-Menü:** „Weile öffnen“, „Neue Notiz“ (wie das systemweite Kürzel), „Beenden“. Unter macOS
  als Symbol in der Menüleiste; das Dock-Symbol bleibt.
- **Beenden:** Tray-Menü, `Strg/⌘ + Q` und „Weile beenden“ in der Befehlspalette (beides nur in
  der Desktop-App). Vor dem Beenden wird alles Ausstehende gespeichert.
- Unter Linux kann das Tray-Symbol unsichtbar sein (GNOME ohne AppIndicator-Erweiterung). Dann
  bleiben erneutes Starten, das Kürzel (nur X11) und `Strg + Q`.

## 4. Historie

- **Phase A – Zeitschieberegler** über dem Dokument: Ziehen zeigt den Stand zum gewählten Zeitpunkt
  schreibgeschützt; geänderte Blöcke farbig markiert, in diesem Schritt entfernte Blöcke stehen
  rot hinterlegt und durchgestrichen an ihrer alten Stelle (F6). Die Leiste nennt die Anzahl
  („2 Blöcke neu oder geändert“, „1 Block entfernt“). „Diesen Stand wiederherstellen“ für einzelne
  Blöcke oder das ganze Dokument (Wiederherstellen = neue Version, nichts wird überschrieben).
- **Phase B – Historie pro Block** (umgesetzt): beim Überfahren eines Blocks eine Uhr im
  Seitenmenü am linken Rand (neben + und Ziehgriff), per Tastatur `Strg/⌘ + Umschalt + H` für den
  Block mit dem Cursor. Öffnet einen Dialog (statt Popover, damit er auch per Tastatur gut bedienbar
  ist) mit allen Fassungen, neueste oben: Zeit, Status (Angelegt/Geändert/Aktuell/Entfernt), Blocktyp
  bzw. Typwechsel, Wort-Diff zur Fassung davor (neu hinterlegt, weggefallen durchgestrichen) und
  „Diese Fassung wiederherstellen“. Nur in bearbeitbaren Dokumenten.

## 5. Kontext-Seitenleiste

- Abschnitte: **Zeitlich nah** (Auswahl ±1 h … ±1 Monat neben der Überschrift, Default ±12 h;
  gemeinsame Tags hervorgehoben), **Parallel bearbeitet**, **Backlinks**, **Personen**.
- Jedes Dokument steht nur einmal: Was schon weiter oben steht, bekommt dort einen Hinweis
  („parallel bearbeitet“, „verlinkt hierher“) statt einer zweiten Karte.
- **Klick** auf einen Eintrag: Vorschau klappt in der Seitenleiste auf (schreibgeschützt).
- **Doppelklick** (oder „Öffnen“ in der Vorschau): wechselt zum Dokument; Verlauf wie im Browser
  (`Cmd/Ctrl+[` / `]`).
- **Daneben öffnen:** `Cmd/Ctrl+Klick` auf einen Eintrag oder „Daneben öffnen“ in der Vorschau
  öffnet das Dokument in einer zweiten Spalte rechts, beide bearbeitbar. In der Befehlspalette
  tut das `Cmd/Ctrl+Enter` (bzw. `Cmd/Ctrl+Klick`), solange ein Dokument offen ist.
  - Die Seitenleiste weicht so lange der zweiten Spalte. Jede Spalte scrollt für sich; unter
    900 px Breite stehen sie untereinander.
  - Kopf der zweiten Spalte: **⇄** tauscht die Seiten, **Allein öffnen** macht sie zum
    Hauptdokument (mit Seitenleiste), **×** schließt sie. Kein „…“-Menü (In den Papierkorb) in der zweiten Spalte.
- **Eigenes Fenster** (13.12.2026, nur Desktop): Symbol (Fenster mit Pfeil) neben „Historie“,
  **Rechtsklick** auf eine Notiz in Timeline oder Seitenleiste (Menü „Öffnen“, „Daneben öffnen“,
  „In neuem Fenster öffnen“), „…“ → „In neuem Fenster öffnen“ in der Notiz bzw.
  „Notiz in neuem Fenster öffnen“ in der Befehlspalette. Aus Timeline und Seitenleiste bleibt das
  Hauptfenster, wo es ist; aus der Notiz selbst geht es zurück. Das Hauptfenster geht zurück, die Notiz
  öffnet in einem eigenen Fenster (Fenstertitel = Titel der Notiz). Jede Notiz hat höchstens ein
  Fenster: Wird sie erneut geöffnet (Timeline, Link, Aufgabe, daneben), kommt ihr Fenster nach vorn.
  Links und Personen im Notizfenster öffnen im Hauptfenster; „Im Hauptfenster öffnen“ holt sie
  zurück. Speichern im Fenster lädt die Timeline im Hauptfenster neu. Schließen speichert; eine
  Notiz, die nie Inhalt hatte, verschwindet. Notizfenster laufen nicht im Hintergrund weiter.
  - Dasselbe Dokument kann nicht in beiden Spalten offen sein.

## 6. Ankerzeit im Dokument

- **Großer Zeitstempel über dem Titel** (z. B. „Samstag, 6. Dezember 2026 · 14:32“), darunter der
  optionale Titel, darunter klein die Tags. Ohne Titel ist die Zeit die Überschrift.
- Klick auf den Zeitstempel öffnet einen Datums-/Zeitwähler mit **Texteingabe** („gestern 15 Uhr“,
  „Mo 9:00“, „vor 2 Stunden“). Deutsche Datumserkennung: Bibliothek noch auszuwählen (zu prüfen),
  sonst eigene einfache Erkennung für die häufigsten Muster.
- Weicht die Zeitzone des Dokuments von der aktuellen ab, wird sie dazu angezeigt.

## 7. Suche

- **Suchfeld oben in der Timeline:** filtert die Liste beim Tippen, Sortierung bleibt zeitlich;
  Treffer im Textanfang hervorgehoben; die **Zeitachse am Rand markiert, wann es Treffer gibt**.
  Unterstützt `#tag` als Filter.
- **Befehlspalette `Cmd/Ctrl+K`** (überall): Dokumente nach Titel/Inhalt finden und direkt öffnen,
  dazu Befehle („Neues Dokument“, „Gehe zu gestern“, „Papierkorb“, „Export“).
- Beide nutzen dieselbe FTS5-Suche im Backend.
- *Gehe zu Datum (F5):* In der Palette „Gehe zu gestern“ und „Gehe zu Datum …“ (füllt „gehe zu “
  ins Feld). Erkennt die Eingabe einen Tag („gestern“, „3.11.“, „letzten Montag“, „3. November
  2025“, wahlweise mit „gehe zu“ davor), steht „Gehe zu Montag, 3. November 2025“ als erster
  Eintrag. Die Timeline scrollt dann zur Tageszeile, hebt sie kurz hervor und setzt den Fokus darauf.
  Gibt es an dem Tag nichts, steht an der Stelle ein Hinweis mit „Dokument für diesen Tag anlegen“.
- *Umsetzung (Phase 3):* `Strg/⌘+K` wird in der Capture-Phase
  abgefangen und hat damit Vorrang vor Kürzeln des Editors. Ohne Eingabe zeigt die Palette die
  8 zuletzt bearbeiteten Dokumente. Beim Schließen kehrt der Fokus dorthin zurück, wo er vorher war.

## 7a. Löschen & Papierkorb (Phase 3)

- „…“ → „In den Papierkorb“ im Dokumentkopf verschiebt in den Papierkorb, geht zur Timeline und zeigt einen
  Hinweis mit **Rückgängig**.
- Papierkorb-Ansicht (Kopfleiste oder Palette): Wiederherstellen, „Endgültig löschen …“ und
  „Papierkorb leeren“. Beides wird **am Knopf selbst bestätigt** (zweiter Klick), nicht in einem
  Systemdialog.
- Wer per „Zurück“ auf ein Dokument im Papierkorb gelangt, sieht es schreibgeschützt mit
  „Wiederherstellen“.

## 7a1. Aufgaben

- Aufgaben schreibt man im Dokument als Checkliste (`/` → „Checkliste“). Es gibt keine eigene
  Eingabe für Aufgaben.
- Ansicht „Aufgaben“ (Reiter in der Kopfleiste oder Palette): offene Aufgaben gruppiert nach Dokument, neuestes
  Dokument zuerst. Klick auf den Dokumentkopf öffnet das Dokument.
- Abhaken direkt in der Liste. Die Aufgabe bleibt durchgestrichen stehen, bis die Ansicht neu
  geöffnet wird, damit ein Fehlklick sofort zurückgenommen werden kann.
- „Erledigt (n)“ ist zugeklappt und zeigt die zuletzt abgehakten Aufgaben mit Dokument und Zeitpunkt.
- Klick auf eine Aufgabe in der Liste öffnet das Dokument und springt zu ihr (Cursor am Ende,
  kurzes Aufleuchten); abgehakt wird nur über das Kästchen.
- Dokumentkarten in Timeline und Seitenleiste zeigen „☐ 2“ (offene Aufgaben) und die nächste
  Fälligkeit, z. B. „☐ 2 · gestern“; rot, wenn überfällig, blau, wenn heute.
- **Fälligkeit:** im Dokument über `/` → „Fälligkeit“; es öffnet sich ein Wähler mit Texteingabe
  („morgen“, „Fr 14 Uhr“, „nächste Woche“, „3.1.“) und Schnellauswahl (Heute, Morgen, Freitag,
  Nächste Woche). Eingefügt wird ein Chip „📅 morgen“. Klick auf den Chip ändert das Datum;
  entfernen durch Löschen des Chips. Überfällige Chips sind rot, heutige blau, bei abgehakten
  Aufgaben grau.
- In der Aufgabenansicht stehen Aufgaben mit Fälligkeit oben in „Überfällig“, „Heute“,
  „Demnächst“ (nach Datum, mit Dokumentname), darunter „Ohne Fälligkeit“ nach Dokument. An jeder
  offenen Aufgabe lässt sich die Fälligkeit setzen, ändern oder entfernen.
- **Erinnerungen** (Desktop): Systemmeldung „Fällig: Preise besorgen – in „Wattturnier““ zur
  Fälligkeit, bei ganztägigen zur eingestellten Uhrzeit; mehrere auf einmal als Sammelmeldung.
  Klick öffnet die Aufgabenansicht. Einstellungen (`Strg/⌘ + ,`, Gruppe „Aufgaben“): an/aus,
  Uhrzeit für ganztägige Aufgaben, „Probemeldung“ zum Prüfen, ob das System Meldungen zeigt.

## 7b. Export (Phase 3)

- „…“ → „Alles exportieren …“ in der Kopfleiste bzw. Palette öffnet zuerst den Ordnerdialog des Systems,
  beginnend im zuletzt gewählten Ordner (anfangs Downloads). Darin entsteht ein neuer Ordner
  `context-export-JJJJ-MM-TT_HHmm`; der Pfad erscheint danach als Hinweis. Abbrechen →
  „Export abgebrochen.“, es wird nichts geschrieben. „Personen als vCard exportieren“ schreibt ohne
  Rückfrage in denselben Zielordner.

## 7c. Personen

- **Reiter „Personen“ in der Kopfleiste** (und Befehlspalette: „Personen öffnen“, „Neue Person“,
  „Personen als vCard exportieren“). Die Liste ist **nach Firma gruppiert** („Ohne Firma“ zuletzt),
  innerhalb nach Nachname. Ein Feld (`/`) zum Suchen und Anlegen: sucht in Name, Firma, Abteilung,
  Position, E-Mail, Telefon, Ort; Auswahl für eine Firma oder „Ohne Firma“. vCard-Import und -Export
  im „…“-Menü neben der Überschrift.
- **Anlegen:** Passt kein Name genau, erscheint „Neue Person „…“ anlegen“. Enter öffnet die genau
  passende Person, sonst den ersten Treffer, sonst legt es an; die Personenseite öffnet sich mit dem
  Cursor im Vornamen. Bewusst kein leeres „+ Neu“ wie bei Dokumenten, damit keine namenlosen
  Einträge entstehen.
- **Personenseite:** Formular in Abschnitten (Name, Organisation, E-Mail, Telefon, Adresse, Web,
  Weiteres). Speichert automatisch (0,5 s nach der letzten Eingabe und beim Verlassen eines Feldes).
  Firma und Abteilung schlagen vorhandene Werte vor, Abteilungen passend zur Firma. Geburtstag als
  „6.12.1980“ oder „6.12.“; ungültige Eingaben werden markiert und nicht gespeichert.
  Rechts: „Notizen mit …“ (Klick öffnet) und „Verlauf“ (was sich wann geändert hat).
- **Im Text:** `@` schlägt Personen und Dokumente vor; „Neue Person „…“ anlegen und erwähnen“, wenn
  kein Name genau passt. Erwähnungen sind grün (Dokument-Links blau, Tags orange); Klick öffnet die
  Person.
- **Seitenleiste im Dokument:** Abschnitt „Personen“ mit Firma · Abteilung · Position, bei
  Abweichung „damals: …“ (Stand zur Ankerzeit, siehe ARCHITECTURE.md 6.10).
- **Löschen** wie bei Dokumenten: Papierkorb mit „Rückgängig“; im Papierkorb eigener Abschnitt
  „Personen“.

## 7d. Einstellungen (13.12.2026)

- Eigene Ansicht statt Abschnitte in der Tastenkürzel-Übersicht, die dort schwer zu finden waren
  (der Dialog hieß „Tastenkürzel“). Erreichbar mit `Strg/⌘ + ,` (macOS-Gewohnheit), über „…“ →
  „Einstellungen“ und die Befehlspalette; in der Kopfleiste steht dann „Einstellungen“ als
  aktiver Reiter.
- Eine Seite mit Gruppen zum Durchscrollen, keine Reiter (dafür sind es zu wenige):
  **Allgemein** (im Hintergrund weiterlaufen, Autostart, Schnellnotiz-Kürzel), **Aufgaben**
  (Erinnerungen), **Daten**, **KI-Agenten** (Zugang, Schreibrecht, Kontaktdaten, Port, Adresse,
  Token, Befehl für Claude Code).
- **Daten** zeigt nur, wo Bibliothek und Backups liegen, und führt mit „Speicherort ändern …“ bzw.
  „Backups und Zielordner …“ zu den eigenen Ansichten. Verschieben, Wechseln und Wiederherstellen
  sind folgenreiche Aktionen und stehen bewusst nicht zwischen einfachen Schaltern.
- Nicht hier: das Zeitfenster der Seitenleiste („Zeitlich nah“) wird dort eingestellt, wo es wirkt.
- In der Browser-Vorschau ein Hinweis; Gruppen ohne Inhalt sind ausgeblendet.
- Die Tastenkürzel-Übersicht ist wieder reine Übersicht und verweist auf `Strg/⌘ + ,`.
- Beim Aufnehmen eines neuen Schnellnotiz-Kürzels lösen App-Kürzel (`Strg/⌘ + K`, `/`, `,`, `Q`)
  nichts aus; der Tastendruck gehört dem Aufnahmefeld.

## 8. Visueller Stil

- Entschieden: Stil aus dem Prototyp übernommen (Hell/Dunkel nach System). Offene Punkte stehen
  gesammelt in [OFFENE_PUNKTE.md](OFFENE_PUNKTE.md).
