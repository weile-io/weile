# Sync zwischen Geräten – Entwurf

Stand 21.12.2026, Entwurf zur Freigabe. Hebt das Nicht-Ziel „Sync zwischen Geräten“ aus
ARCHITECTURE 1 auf.

## Absicht

Der Nutzer wechselt sehr häufig zwischen einem Windows-Rechner und einem MacBook. Der Mac ist auch
offline unterwegs. Auf **beiden** Geräten muss alles lesbar und bearbeitbar sein. Kommt der Mac
zurück, soll der andere Rechner alle Änderungen haben, und umgekehrt. Es soll nichts verloren
gehen, auch nicht, wenn auf beiden Geräten an derselben Stelle gearbeitet wurde.

Dass für den Sync **beide Geräte laufen** (wach, Weile gestartet, im selben Netz), ist für den
Nutzer in Ordnung. Ein Server oder Cloud-Dienst ist nicht nötig und nicht gewollt.

## Vom Nutzer entschieden (21.12.2026)

1. **Konflikt im selben Block** (beide Geräte haben denselben Block geändert, ohne die Änderung des
   anderen zu kennen): **sichtbar markieren**. Bis zur Entscheidung gilt die spätere Fassung; die
   andere bleibt erhalten und ist mit einem Klick wählbar.
2. **Was synchronisiert wird:** im Prinzip alles. Ausgenommen ist nur, was zum Gerät gehört
   (Vorschlag unten, vom Nutzer bestätigt).
3. **Papierkorb gegen Bearbeitung:** Die Notiz kommt mit Hinweis aus dem Papierkorb zurück.
   **Endgültig gelöscht gegen Bearbeitung:** Weile **fragt** „Endgültig löschen“ oder „Behalten“
   und wartet mit dem Löschen, bis entschieden ist.
4. **Einschalten:** Sync wird bewusst eingeschaltet. Bestehende Bibliotheken werden **nie
   zusammengeführt**. Das beitretende Gerät übernimmt die Bibliothek des anderen; seine bisherige
   wird vorher gesichert und dann ersetzt.
5. **Ansatz:** eigenes Änderungsprotokoll auf Ebene der Versionen (A), nicht die
   SQLite-Session-Erweiterung (B).
6. **Transport:** direkt im lokalen Netz, in Weile eingebaut, ohne Zusatzprogramm und ohne Cloud.
7. Gleichberechtigte Geräte statt Master/Nebeninstanz (eine Nebeninstanz, die offline schreibt,
   bräuchte dasselbe Zusammenführen).

## Ziele

- Zwei (später beliebig viele) Geräte halten **eine** Bibliothek gemeinsam. Jedes arbeitet offline
  voll auf seiner lokalen Kopie.
- Sobald zwei gekoppelte Geräte sich im Netz sehen, gleichen sie sich ohne Zutun ab, danach
  laufend, solange beide verbunden sind (Änderungen in Sekunden drüben).
- **Konvergenz:** Haben zwei Geräte dieselben Änderungen erhalten, zeigen sie denselben Stand,
  unabhängig von der Reihenfolge des Eintreffens.
- Konflikte werden markiert und lassen sich in der App auflösen; die Auflösung synchronisiert
  sich.
- Ein Status zeigt jederzeit, wann mit welchem Gerät zuletzt abgeglichen wurde.

## Nicht-Ziele

- Kein Server, kein Cloud-Ordner als Transport (später als weiterer Transport möglich, das Protokoll
  ist dafür offen), kein Sync über das Internet. Wer das will, kann ein VPN wie Tailscale nutzen;
  Weile tut dafür nichts Besonderes.
- Kein Zusammenführen bestehender Bibliotheken.
- Kein Zusammenführen auf Zeichenebene innerhalb eines Blocks (kein CRDT).
- Kein Mobilgerät.
- Kein Sync zwischen verschiedenen Weile-Versionen (siehe Versionen).

## Anti-Ziele (wäre ein Fehlschlag, auch wenn es technisch läuft)

- Eine Eingabe geht verloren: im offenen Editor, durch einen Konflikt, durch Löschen auf dem
  anderen Gerät.
- Zwei Geräte zeigen dauerhaft unterschiedliche Stände (Divergenz), ohne es zu merken.
- Eine fremde Maschine im Netz kann Notizen lesen oder einspielen.
- Sync, der still ausfällt: Der Nutzer glaubt, abgeglichen zu sein, ist es aber nicht.
- Eine endgültige Löschung wird ohne Rückfrage durch eine ältere Kopie rückgängig gemacht, oder
  eine Bearbeitung wird ohne Rückfrage durch eine endgültige Löschung vernichtet.

## Ansätze

- **Gewählt (A): eigenes Änderungsprotokoll auf Ebene der Versionen.** Übertragen werden die
  Versionen, die Weile ohnehin speichert (`block_versions`, `structure_versions`,
  `document_versions`, `person_versions`) und wenige weitere Datensätze. Das Zusammenführen kennt
  die Bedeutung (Blockreihenfolge, Coalescing, Löschen) und erkennt Konflikte genau dort, wo sie
  markiert werden sollen. Abgeleitetes wird nicht übertragen, sondern neu berechnet. Nachteil: Jede
  neue Art von Daten muss künftig den Sync mitdenken.
- Verworfen (B): SQLite-Session-Erweiterung. Zeichnet Zeilenänderungen automatisch auf, kennt aber
  keine Bedeutung: Die Blockreihenfolge ist eine JSON-Zeile, überschriebene (coalescte) Versionen
  sähen wie Konflikte aus, abgeleitete Tabellen müssten herausgefiltert werden. Konfliktmarkierung
  und Löschabfrage wären trotzdem eigener Code, auf unpassender Ebene.
- Verworfen: CRDT pro Dokument (Yjs; BlockNote unterstützt es). Führt still zusammen, der Nutzer
  will Konflikte sehen; die Blockhistorie müsste neu gebaut werden.
- Verworfen: Datenbank im Cloud-Ordner oder auf einer Netzwerkfreigabe (WAL funktioniert über
  Netzwerk-Dateisysteme nicht, sqlite.org/wal.html; Sync-Dienste trennen Datenbank und WAL;
  ganze Datei = „der Letzte gewinnt“ für alles). cr-sqlite (Pflegezustand unklar), Turso Sync
  (braucht Server), Litestream/LiteFS (nur ein Schreiber).
- Verworfen: Master mit übergebbarem Schreibrecht. Deutlich einfacher, aber der Nutzer muss
  unterwegs alles bearbeiten können.

## Entwurf

### 1. Begriffe

- **Gerät:** eine Installation mit eigener lokaler Bibliothek. Kennung `deviceId` (UUID, beim ersten
  Einschalten angelegt, gespeichert **außerhalb** der Datenbank in `device.json` im Konfigurationsordner der App,
  damit eine kopierte oder wiederhergestellte Datenbank sie nicht mitnimmt), Anzeigename (Host-Name,
  änderbar).
- **Verbund:** die Geräte, die eine Bibliothek gemeinsam halten. Kennung = die vorhandene
  `libraryId`.
- **Änderung:** ein Datensatz, den genau ein Gerät erzeugt hat, mit `(origin_device, seq)`:
  `seq` zählt pro Gerät streng steigend hoch, Lücken sind erlaubt (eine neue Revision ersetzt den
  alten Eintrag durch einen mit höherem `seq`); ein Wert wird nie wiederverwendet, auch nicht nach
  dem Löschen (Tabelle `sync_seq(origin_device, last_seq)` hält den Höchststand pro Gerät).
  Ausnahme: Eine Wiederherstellung aus einem Backup bringt dessen niedrigeren `sync_seq` zurück;
  nach Abschnitt 9 nimmt sie das Gerät aus dem Verbund (Etappe 3). **Nachtrag 3a (U6):** Damit
  schon vergebene `seq`-Werte nie wiederkehren, bekommt das Gerät beim Wiederherstellen und beim
  Beitreten eine **neue `deviceId`** (`device.json` wird neu geschrieben); die alte Kennung bleibt
  als Ursprung im Protokoll der anderen. Eine Sitzung, deren Gegenstelle mehr von der eigenen
  Kennung kennt als das Gerät selbst (geklonte Datenbank), pausiert mit dem Hinweis, neu
  beizutreten. **Nachtrag 3b (R12):** Die `deviceId` gilt je Bibliothek. `device.json` führt je
  `libraryId` die benutzten Kennungen mit dem höchsten gesehenen eigenen `seq` (Höchststand), und die
  Bibliothek merkt sich in der Einstellung `lastDevice`, unter welcher sie zuletzt lief (nicht im
  Schnappschuss für andere Geräte). Beim Öffnen behält sie diese nur, wenn sie dort für diese
  Bibliothek steht und die Bibliothek nicht hinter dem Höchststand liegt; sonst bekommt sie eine neue
  und verlässt den Verbund. Wiederherstellen, Beitreten und „Bibliothek aus Sicherung anlegen“ geben
  immer eine neue. Eine Bibliothek zu wechseln oder zu verschieben ändert ihre Kennung nicht. Jedes
  Gerät weiß pro anderem Gerät, bis zu welchem `seq` es alles hat (Versionsvektor).

### 2. Datenmodell (Migration 0016 ff.)

- **Global eindeutige Versionen:** Jede Version in `block_versions`, `structure_versions`,
  `document_versions`, `person_versions` bekommt `uid TEXT UNIQUE` (UUIDv7), `origin_device`,
  `hlc` (hybride logische Uhr, siehe 3) und `rev` (Revision: zählt hoch,
  wenn die Version durch Coalescing überschrieben wird) und `bases` (JSON: die Version(en)
  desselben Objekts **samt Revision** `[uid, rev]`, die das Gerät beim Schreiben als aktuell kannte;
  leer bei `create`). `version_id INTEGER` bleibt
  als lokaler Schlüssel; Bestandsdaten bekommen beim Migrieren eine `uid` als zufällige
  Hex-Kennung (32 Zeichen, keine UUID), `origin_device = ''` (Gerät `""` heißt „noch keinem Gerät zugeordnet“; `Store::with_device` ordnet
  beim ersten Öffnen mit Gerätekennung zu) und `hlc` aus `last_edit`.
- **Protokoll:** Tabelle `sync_changes(origin_device, seq, kind, uid, hlc)` – ein Eintrag pro
  übertragbarem Datensatz in der Reihenfolge, in der das Gerät ihn erzeugt oder geändert hat.
  **Coalescing:** Wird eine eigene Version innerhalb des 30-s-Fensters überschrieben, erhält sie
  `rev + 1` und einen neuen Eintrag mit höherem `seq` (dieselbe `uid`); der Empfänger ersetzt per
  `uid`, wenn `rev` höher ist. Coalescing bleibt also auch bei laufender Verbindung erhalten (die
  Historie wird nicht feinkörniger). Weil `bases` die Revision nennt, gilt eine fremde Version, die
  auf Revision 1 aufbaute, als **nebenläufig** zu Revision 2 derselben Version – eine spätere
  Bearbeitung im Coalescing-Fenster geht so nicht still verloren, sondern wird zum Konflikt, falls
  der Inhalt abweicht.
  Eine **fremde** Version wird nie coalesct: Bearbeitet man einen Block, dessen aktuelle Version von
  einem anderen Gerät stammt, entsteht immer eine neue Version.
- **Gegenstellen:** `sync_peers(device_id, name, public_key, received_seq, sent_seq, last_seen,
  last_error, schema_version)`. **Umgesetzt (3a, Migration 0018):** `device_id, name, fingerprint
  (UNIQUE), address, acked (Versionsvektor, JSON), last_seen, last_sync, last_error, app_version,
  schema_version, paired_at, last_check`; statt `public_key` steht der Fingerabdruck (7), statt
  `received_seq`/`sent_seq` der bestätigte Vektor `acked`. Nicht übertragen; der Schnappschuss
  zum Beitreten leert die Tabelle.
- **Konflikte:** `sync_conflicts(object_kind, object_id, target, kind, winner_uid, other_uids)` ist
  eine **abgeleitete** Tabelle (Etappe 2): Jedes Gerät berechnet sie aus denselben Versionen, darum
  ist sie nicht synchronisiert. Die Auflösung ist eine normale Version, die alle Köpfe als Basis
  nennt; dadurch sind Markierung und Auflösung auf allen Geräten gleich.
- **Grabsteine:** `sync_deletions(uid, target_kind, target_id, parent_uid, decision, known,
  origin_device, hlc, at)` (Etappe 2, ersetzt `purged` und `purge_questions`; Grabstein:
  `parent_uid` NULL) – nur Kennungen, kein Inhalt (verträgt sich mit „wirklich weg“). `known` ist der Versionsvektor des
  löschenden Geräts im Moment der Löschung; damit ist eindeutig, welche Bearbeitungen es **nicht**
  kannte (4.6). Grabsteine werden nie gelöscht (wenige Bytes pro Dokument). Später eintreffende Versionen eines Grabsteins
  lösen die Löschabfrage aus (siehe 4.6) statt das Objekt still wiederzubeleben.
- **Löschabfragen:** Antworten sind Zeilen in `sync_deletions` mit `parent_uid` (= beantwortete
  Löschung) und `decision` (`purge`/`keep`) – synchronisiert (4.6). Die Frage selbst ist abgeleitet.

### 3. Reihenfolge und Uhren

Jede Version trägt einen HLC-Zeitstempel (physische Zeit in ms, Zähler, Geräte-ID als letzter
Gleichstand-Brecher). Beim Empfang wird die eigene Uhr auf `max(eigene, empfangene)` vorgestellt.
„Spätere Fassung“ heißt: höherer HLC. Damit ist die Reihenfolge auf allen Geräten gleich, auch
wenn eine Systemuhr falsch geht. `valid_from`/`last_edit` bleiben die echte Bearbeitungszeit für
Historie und Zeitachse.

**Nebenläufig** (= Konflikt-Kandidat) sind zwei Versionen desselben Objekts, wenn keine die andere
(in ihrer aktuellen Revision) in ihren `bases` (transitiv) enthält.

### 4. Zusammenführen

Das Einspielen läuft pro empfangenem Paket in einer Transaktion, danach werden die abgeleiteten
Daten (`links`, `tags`, `tasks`, `task_due`, `mentions`, `search_text`/FTS) der betroffenen
Dokumente neu berechnet, wie beim Speichern. Alle Regeln sind deterministische Funktionen der
Versionen, nicht der Ankunftsreihenfolge.

1. **Blockinhalt:** Typ, `content` und jeder Schlüssel von `props` werden **getrennt**
   zusammengeführt, jeweils höherer HLC gewinnt. Hakt man auf dem Mac eine Aufgabe ab
   (`props.checked`) und ändert auf Windows ihren Text (`content`), ist das **kein** Konflikt;
   beides gilt. Nebenläufig **unterschiedlich** geänderter `content` (oder derselbe
   `props`-Schlüssel bzw. Typ unterschiedlich) ergibt einen Konflikt (Ziel: der Block). Gleicher
   Inhalt = kein Konflikt. Das Ergebnis eines solchen Zusammenführens wird als neue Version
   gespeichert, die beide als Basis nennt. **Umgesetzt in Etappe 2 anders:** kein gespeichertes
  Ergebnis; der Stand ist eine Funktion der Köpfe, die nächste Bearbeitung oder Konfliktauflösung
  nennt alle Köpfe als Basis (sonst entstünden auf zwei Geräten zwei verschiedene
  Zusammenführungs-Versionen, die wieder zusammengeführt werden müssten). (Fälligkeit und Phase einer Aufgabe stecken als Chips im
   `content` und konkurrieren deshalb mit Textänderungen; das ist hingenommen.)
2. **Block gelöscht gegen Block bearbeitet** (nebenläufig): Die Bearbeitung gewinnt, der Block
   bleibt, Konflikt „Auf <Gerät> gelöscht“ mit der Wahl „Löschen“ / „Behalten“.
3. **Blockreihenfolge** (`structure_versions`): Drei-Wege-Zusammenführung der ID-Bäume gegen die
   gemeinsame Basis-Version: Einfügungen beider Seiten bleiben; Entfernen wird übernommen, außer der
   Block wurde auf der anderen Seite bearbeitet (dann 2.); beide verschieben denselben Block → höherer
   HLC gewinnt; zwei Einfügungen an derselben Stelle → Reihenfolge nach HLC. Das Ergebnis wird als
   neue Strukturversion gespeichert, die beide Seiten als Basis nennt (**Etappe 2:** nicht
   gespeichert, wie in 1.; „geändert“ heißt neu, anderer Elternblock oder nicht in der längsten
   gemeinsamen Teilfolge der Geschwisterlisten). Reihenfolge-Konflikte werden
   **nicht** markiert (es geht nichts verloren).
4. **Titel, Zeitpunkt, Art (Notiz/Thema):** pro Feld höherer HLC gewinnt. Ein nebenläufig
   unterschiedlich geänderter **Titel** wird wie ein Block markiert; Zeitpunkt und Art nicht.
5. **Papierkorb gegen Bearbeitung:** Eine nebenläufige Bearbeitung holt das Dokument aus dem
   Papierkorb, Hinweis „Aus dem Papierkorb geholt, weil auf <Gerät> geändert“.
6. **Endgültig gelöscht gegen Bearbeitung:** Gibt es Versionen des Dokuments, die nicht im
   `known`-Vektor des Grabsteins enthalten sind, wird **nicht** gelöscht. Es entsteht eine
   Löschabfrage (synchronisiert). Das Gerät mit diesen Bearbeitungen zeigt: „<Titel> wurde auf
   <Gerät> endgültig gelöscht. Hier wurde es seitdem bearbeitet.“ → „Endgültig löschen“ /
   „Behalten“; das löschende Gerät zeigt dieselbe Frage („Auf <Gerät> wurde es seitdem
   bearbeitet“). Bis zur Antwort bleibt das Dokument dort, wo es noch existiert, markiert.
   **Die erste Antwort gilt** (kleinster `answered_hlc`, deterministisch); die Frage verschwindet
   dann auf allen Geräten, mit Hinweis auf die getroffene Wahl. „Endgültig löschen“ führt die
   Löschung überall aus. „Behalten“ hebt den Grabstein auf, und das Gerät mit dem Dokument sendet
   den vollständigen Stand samt Historie erneut, so dass es auf dem löschenden Gerät wieder
   erscheint. Ohne Bearbeitungen außerhalb von `known` wird ohne Rückfrage gelöscht.
7. **Personen:** `PersonData` feldweise zusammenführen (Name, Firma, … jeweils höherer HLC);
   nebenläufig unterschiedlich geänderte Felder werden als Konflikt der Person markiert.
   Papierkorb und endgültiges Löschen wie bei Dokumenten.
8. **Anhänge:** unveränderlich, nach SHA-256 benannt. Metadaten-Zeile mit; die Datei wird
   angefordert, sobald ein Block auf einen fehlenden Hash verweist. Bis sie da ist, zeigt der Block
   „Wird von <Gerät> geladen …“ (in Etappe 4 mit anderem Text umgesetzt, dort Abweichung 11). Die Bereinigung
   verwaister Anhänge (`gc_attachments`) darf nichts löschen, worauf eine noch nicht vollständig empfangene Version verweisen könnte (Builder legt die
   Regel fest; im Zweifel nur Anhänge löschen, die auf allen bekannten Geräten bestätigt verwaist
   sind, oder erst nach vollständigem Abgleich).
9. **Leere Dokumente:** Ein Dokument, das nie Inhalt hatte (`never_had_content`), wird **nicht**
   übertragen, bis es Inhalt bekommt. `discard_if_empty`/`discard_empty_documents` bleiben damit
   lokal und brauchen keinen Grabstein.
10. **Mengen ohne Konflikt** (Vereinigung): `reminders_sent`, `mail_imports`, `event_notes`.
    Haben beide Geräte offline eine Notiz zum **selben Termin** angelegt, bleiben beide (es sind
    Inhalte des Nutzers, Weile löscht nichts davon); der Termin verweist auf die mit dem kleineren
    HLC, und beide Notizen zeigen den Hinweis „Zu diesem Termin gibt es 2 Notizen“ mit Link auf die
    andere.
11. **Kalender-Abos:** Liste (`calendars` ohne Abrufstatus) synchronisiert, feldweise höherer HLC;
    `calendar_events` ist Zwischenspeicher und wird **nicht** übertragen, sondern von jedem Gerät
    selbst abgerufen. Termine können dadurch nicht durch den Sync doppelt werden: Sie sind pro Gerät
    über `(calendar_id, uid, instance)` eindeutig, jeder Abruf ersetzt sie vollständig, und beide
    Geräte haben dieselbe `calendar_id`. Die URL ist oft geheim und geht nur über die verschlüsselte
    Verbindung.
    **Dasselbe Abo zweimal:** Fügt man dieselbe Adresse offline auf beiden Geräten hinzu, entstehen
    zwei Abos mit verschiedener Kennung und damit doppelte Termine. Regel: Abos mit gleicher
    normalisierter URL (`calendar::normalize_url`) werden beim Einspielen zu einem
    zusammengelegt – es bleibt die Kennung mit dem kleineren HLC, `event_notes` des anderen werden
    umgehängt, der Zwischenspeicher des anderen verworfen. Dieselbe Prüfung gehört auch lokal in
    `add_calendar` (heute fehlt sie: dieselbe Adresse zweimal ergibt schon ohne Sync doppelte
    Termine). Test: gleiche URL auf zwei Geräten offline hinzufügen, abgleichen → ein Abo, jeder
    Termin einmal.
12. **KI-Agenten:** Ihre Änderungen sind normale Versionen (mit `by_agent`), synchronisiert wie
    alle. `agent_log` bleibt pro Gerät.

### 5. Was pro Gerät bleibt

Nicht synchronisiert: `backupDir`, `secondBackupDir`, `exportDir`, `agentImportDir`, `agentToken`,
`agentPort`, `agentAccess` und alle `agentAllow*`/`agentPeopleDetails`, `quickNoteShortcut` und die
übrigen Kurzbefehle, Hintergrund/Autostart, `language`, `mail`/`mailInbox`/`mailInboxStatus`,
`agent_log`, Sicherungen, `calendar_events`, Abrufstatus der Kalender.
Synchronisiert: `contextWindow`, `reminders` (Uhrzeit ganztägiger Erinnerungen) und künftige
Einstellungen, die die Bibliothek betreffen. Neue Einstellungen werden ausdrücklich einer der beiden
Gruppen zugeordnet (eine Liste im Code, ein Test schlägt bei nicht zugeordneten Schlüsseln an).

**Mail-Eingang:** läuft nur auf einem Gerät. Beim Einschalten auf einem zweiten Gerät des Verbunds
fragt Weile, ob er dort ausgeschaltet werden soll. `mail_imports` wird trotzdem synchronisiert, als
zweiter Schutz gegen Dubletten.

### 6. Offener Editor

**Umgesetzt in Etappe 4,** aber ohne Neuladen; siehe „Abweichungen in Etappe 4“, 10 und 13.

Der Sync kann – anders als Agenten – nicht abgewiesen werden. Trifft eine Änderung für ein
Dokument ein, das in einem Editor (Hauptfenster, Seite-an-Seite, Notizfenster) offen ist: Der
Editor speichert zuerst ausstehende Eingaben (wie vor einer Wiederherstellung), dann wird
eingespielt, dann lädt der Editor das Dokument neu, Cursor und Scrollposition bleiben (so gut es
geht). Ein kurzer Hinweis „Auf <Gerät> geändert“ erscheint. Während der Nutzer tippt, darf das
Neuladen bis zu einer Tipp-Pause (≈ 1–2 s) warten; Eingaben dürfen dabei nie verloren gehen
(Anti-Ziel). Wie das technisch geschieht, entscheidet der Builder.

### 7. Transport im lokalen Netz

**Mehr als zwei Geräte:** Das Protokoll arbeitet mit Versionsvektoren und leitet weiter: Was B von
A hat, gibt B auch an C weiter. Damit funktionieren drei und mehr Geräte ohne Sonderfall. Getestet
und in der Oberfläche ausgefeilt wird zunächst der Fall mit zwei Geräten; die Eigenschaftstests
(Etappe 2) laufen auch mit drei. Aufräumen, das alle Geräte betrifft (verwaiste Anhänge), wartet,
bis alle bekannten Geräte den Stand bestätigt haben. Ein entferntes Gerät zählt dafür nicht mehr.

- **Finden:** mDNS/DNS-SD, Dienst `_weile-sync._tcp`, mit `libraryId`-Hash und `deviceId` im
  TXT-Eintrag (keine Klartext-Namen von Notizen). Zusätzlich manuelle Eingabe „Adresse:Port“ als
  Rückfall (Netze, in denen mDNS gesperrt ist; Tailscale). **Umgesetzt (3b):** `mdns-sd`, reines
  Rust; der TXT-Eintrag nennt auch Gerätename und Umgebung (DEV, TEST, PROD finden sich nur
  untereinander). Ankündigungen sind ungeprüft und taugen nur zum Anzeigen und als Adresse für einen
  Versuch. Die eigene Adresse zum Abtippen zeigt die Ansicht (R22: nur private IPv4, ohne Docker, WSL
  und virtuelle Maschinen, Tunnel zuletzt).
- **Lauschen:** nur wenn Sync eingeschaltet ist, auf einem festen, in den Einstellungen änderbaren
  Port (TEST/DEV wie beim MCP-Port mit eigenem Vorgabewert). **Umgesetzt (3a):** gelauscht wird nur
  nach `weile_sync::start`. **3b:** Vorgaben 47331 (PROD), 47332 (TEST), 47333 (DEV); einen belegten
  Port versucht Weile von selbst weiter.
- **Kopplung:** Jedes Gerät hat ein Schlüsselpaar (Ed25519 o. ä., privater Schlüssel im
  Schlüsselbund des Systems wie das Mail-Passwort). Kopplung einmalig: Auf beiden Geräten erscheint
  derselbe sechsstellige Code (aus beiden öffentlichen Schlüsseln abgeleitet), der Nutzer bestätigt
  auf beiden „Stimmt überein“. Danach werden nur gekoppelte Schlüssel angenommen.
  **Umgesetzt (3a), Abweichung 2:** Der Code wird nicht nur aus den Schlüsseln abgeleitet, sondern
  mit Festlegung (Commitment): B schickt zuerst `SHA-256(Label ‖ nB)` (Label
  `weile-pair-commit`), A antwortet mit `nA`, erst dann
  deckt B `nB` auf. Der Code ist `SHA-256(Label ‖ X ‖ fpA ‖ fpB ‖ nA ‖ nB)` (Label `weile-pair-code`, erste 4 Byte Big Endian
  mod 10⁶, sechsstellig mit führenden Nullen); `X` ist der TLS-Exporter der Sitzung, bindet den
  Code also an genau diese Verbindung. Ohne Festlegung könnte jemand in der Mitte so lange
  Schlüssel erzeugen, bis die sechs Ziffern passen (rund 10⁶ Versuche); so hat er einen Versuch
  (1 : 10⁶). Eine Weiterleitung zwischen A und B ergibt auf beiden Seiten verschiedene Codes.
  **3b, Abweichung 2:** Kopplungen nimmt ein Gerät nur nach „Gerät hinzufügen“ an, 5 Minuten lang und
  höchstens eine; sonst könnte jeder im Netz Codes auf den Bildschirm bringen. Statt der
  Bibliothekskennung geht nur ein an die Verbindung gebundener Hash davon hinaus.
  **Schlüssel (R14–R16):** im Schlüsselbund je Bibliothek **und** Gerätekennung einer. Ein neuer
  Schlüssel bringt immer eine neue Gerätekennung mit; er entsteht nie still, solange Gegenstellen
  eingetragen sind, sondern nur auf „Neuen Schlüssel erzeugen“ (früher „Neu koppeln“) oder beim
  „Wieder verbinden“, wenn sonst niemand verloren geht.
- **Verbindung:** gegenseitig authentifiziert und verschlüsselt (TLS mit festgenagelten Schlüsseln
  oder Noise; Builder wählt eine etablierte Bibliothek, keine eigene Kryptografie).
  **Umgesetzt (3a), Abweichung 3:** nur TLS 1.3 (rustls, Krypto aws-lc-rs) mit selbst signierten
  Ed25519-Zertifikaten, beide Seiten zeigen eines vor, kein Wiederaufnehmen von Sitzungen. Die
  Gegenstelle wird am **Fingerabdruck** erkannt (SHA-256 über das DER von SubjectPublicKeyInfo, hex
  klein, 64 Zeichen; Modell Syncthing), Name und Gültigkeit des Zertifikats zählen nicht. Noise
  (`snow`) wurde nicht gewählt: rustls ist im Projekt, der Pflegezustand von `snow` unklar. Ein
  einziger Port: vor dem TLS-Handshake schickt die verbindende Seite ein Klartext-Byte (`S` Sitzung,
  gegen `sync_peers` festgenagelt; `P` Kopplung, nimmt jeden Schlüssel an); eine Kopplungsverbindung
  gelangt nie in eine Sitzung. Rahmen: 4 Byte Länge (Big Endian) + JSON, höchstens 16 MiB;
  Anhang-Stücke 1 MiB; Protokollversion 1.
- **Ablauf:** Begrüßung mit Protokoll- und Schema-Version, `libraryId`, Versionsvektor; jede Seite
  sendet, was der anderen fehlt, in Paketen (bestätigt, wiederaufnehmbar nach Abbruch); danach
  bleibt die Verbindung offen und jede lokale Speicherung wird sofort nachgeschoben. Anhänge auf
  Anforderung, gestückelt.
- **Lebenszeichen (3b, Abweichung 5, R1):** Wer 10 s nichts geschrieben hat, schickt `ping`; nach 30 s ohne
  ein Byte gilt die Verbindung als tot (zugeklappter Laptop, anderes WLAN). Es gibt keine Antwort
  darauf: Eine Seite, die gerade einspielt, könnte nicht antworten.
- **Mehrere Adressen (3b):** Alle bekannten werden zugleich versucht; welche die richtige ist, zeigt der
  festgenagelte Handshake.
- **Systemabfragen:** macOS fragt beim ersten Zugriff aufs lokale Netz um Erlaubnis
  (Datenschutz → Lokales Netzwerk), Windows-Firewall beim ersten Lauschen. Die Sync-Einstellungen
  erklären beides und erkennen, wenn kein Gerät gefunden wird, mit dem Hinweis auf diese Stellen.
  **3b:** `src-tauri/Info.plist` nennt Zweck und Dienst. Nach Apple TN3179 (ab macOS 15) brauchen
  Suche und ausgehende Verbindungen die Erlaubnis, eingehende nicht. Auf echten Geräten noch nicht
  geprüft (`docs/SYNC_TESTING.md`).

### 8. Versionen

Protokoll- und Schema-Version stehen in der Begrüßung. Weichen sie ab, wird nichts übertragen;
beide zeigen „Sync pausiert: <Gerät> hat Weile X, dieses Gerät Y. Bitte aktualisieren.“ Änderungen
sammeln sich lokal und gehen nach dem Update raus.

### 9. Einschalten, Beitreten, Verlassen

Einstellungen → neue Seite **„Sync“** (**3b:** eigene Ansicht im Menü „…“, in den Einstellungen nur der
Stand und ein Knopf dorthin; vorerst nur in DEV und TEST, Abweichung 1):

- **Gerät A:** „Sync einschalten“ → legt `deviceId`, Schlüssel an, beginnt zu lauschen. Zeigt
  „Warte auf ein anderes Gerät …“.
- **Gerät B:** „Mit einem Gerät verbinden …“ → Liste der gefundenen Geräte (oder Adresse
  eingeben) → Code vergleichen → Warnung: „Die Bibliothek auf diesem Gerät wird durch die von
  <A> ersetzt. Eine Sicherung wird vorher angelegt.“ (mit Zahl der Notizen, die B heute hat) →
  Sicherung „vor Sync“ → A schickt einen vollständigen Schnappschuss (`VACUUM INTO`, ohne
  gerätebezogene Einstellungen) und die Anhänge → B prüft (`integrity_check`), übernimmt ihn wie
  „Bibliothek aus Sicherung anlegen“ und setzt ab dann inkrementell fort.
  **3b, Abweichungen 3 und 4:** Die Warnung kommt **vor** dem Codevergleich, denn `join` lädt und
  ersetzt direkt nach der Kopplung. Sie nennt beide Geräte und wessen Notizen bleiben; dieselbe
  Richtung steht noch einmal beim Code, auf beiden Geräten. Kommen bis zum Beginn Notizen dazu, fragt
  Weile erneut. Es gibt zwei Wege: **Beitreten** (die Bibliothek hier wird ersetzt) und **Wieder
  verbinden** (gleiche Bibliothek: Es wird zusammengeführt, nichts ersetzt). Weile erkennt an der
  Bibliothekskennung, welcher passt. Scheitert ein Beitritt nach der Kopplung, nimmt B sie mit
  `leave` zurück (R2); ist A dann nicht erreichbar, entfernt man den Eintrag dort von Hand.
- **Status** auf der Seite und unauffällig in der Kopfzeile: „Abgeglichen mit Mac · vor 2 Min.“ /
  „Mac nicht erreichbar seit 3 Std.“ / „Sync pausiert …“ / Zahl offener Konflikte.
- **Gerät entfernen / Sync ausschalten:** Das Gerät behält seinen Stand als normale Bibliothek;
  die anderen vergessen seinen Schlüssel. **Umgesetzt (3a, Nutzerentscheidungen U2 und U4):**
  Entfernen gilt im **ganzen Verbund** und ist **endgültig je Fingerabdruck**: ein synchronisierter
  Datensatz je Fingerabdruck (`sync_removals`, Protokoll-Art `device_removal`, Prüfwert-Präfix
  `rmv:`) lässt jedes Gerät die Gegenstelle vergessen und ihre Sitzung schließen; `removed = true`
  bleibt auf allen Geräten, kein Datensatz kann es zurücknehmen. Ein entferntes Gerät kommt nur
  wieder hinein, indem es einen **neuen Schlüssel** erzeugt („neu koppeln“) und normal mit Code
  koppelt. Grund: `origin_device` eines Datensatzes ist nicht authentifiziert; ein entferntes
  (etwa gestohlenes) Gerät könnte sonst eine Rücknahme fälschen. (Die frühere Entscheidung U3,
  „die neuere Entscheidung gewinnt, erneutes Koppeln hebt die Entfernung auf“, ist damit ersetzt;
  umgesetzt in der Abschlussrunde von 3a: `sync_removals.removed` ist immer 1, ein Datensatz mit
  `removed = 0` wird abgewiesen, Koppeln eines entfernten Schlüssels wird in beiden Rollen mit
  „Neu koppeln“ abgelehnt.) Ein Datensatz über den eigenen Schlüssel wird abgewiesen. Kehrseite:
  Jedes gekoppelte Gerät kann jeden Schlüssel endgültig entfernen (auch ein gestohlenes Gerät,
  solange es selbst noch nicht entfernt ist); Abhilfe ist „Neu koppeln“.
- **Pause und Verlassen (3b, Nutzerentscheidung V2)** sind getrennt. Pause: kein Lauschen, kein Abgleich,
  die Kopplung bleibt. Verlassen: endgültig, mit Rückfrage. **Abweichung 6:** Verlassen meldet sich mit
  `leave` bei den erreichbaren Geräten ab, die das gehende sofort entfernen und es bestätigen; die
  übrigen nennt die Oberfläche, dort entfernt man es von Hand.

**Zusammenspiel mit vorhandenen Funktionen:**
- **Sicherung wiederherstellen** auf einem Gerät im Verbund würde dessen Stand zurücksetzen und die
  Zähler durcheinanderbringen. Darum: vorher Warnung, das Gerät verlässt den Verbund; danach kann
  es wieder beitreten (= Stand vom anderen Gerät übernehmen) oder allein weiterarbeiten.
  **Nachtrag 3a (U6, automatisch repariert):** `restore_backup` vergibt dabei eine neue
  `deviceId`; `join` koppelt immer unter einer neuen Kennung. **3b:** Der Schlüssel wird dabei
  ebenfalls neu. Zurück kommt das Gerät mit „Wieder verbinden“; dabei kommt auch das Neuere wieder. Der
  alte Geräteeintrag bleibt auf den anderen Geräten stehen, bis man ihn entfernt.
- **Zweiter Sicherungsort:** Nach dem Beitreten teilen sich die Geräte die `libraryId`. Damit
  zwei Geräte mit demselben zweiten Ordner sich nicht gegenseitig Sicherungen wegräumen, kommt die
  `deviceId` (kurz) in den Dateinamen der Sicherungen, und `prune_matching` räumt nur die eigenen
  auf.
- **Bibliothek verschieben:** unverändert möglich (gleiche Datenbank, gleiche `deviceId`).
- **Andere Bibliothek öffnen:** Sync gilt für die geöffnete Bibliothek; eine fremde Bibliothek
  ist nicht im Verbund. **3b:** Jeder Wechsel hält den Knoten vorher an. Ein Fenster, das noch die
  frühere Bibliothek zeigt, darf in die neue nichts schreiben und bietet das Neuladen an.
- **Lock-Datei `weile.lock`:** bleibt; sie betrifft einen Ordner, nicht den Sync.

### 10. Konflikte in der Oberfläche

**Umgesetzt in Etappe 4** mit einem eigenen Dialog; siehe „Abweichungen in Etappe 4“, 7, 8 und 14 bis 17.

- Markierter Block: dezente Markierung am Rand „Auf zwei Geräten geändert“. Klick öffnet die
  Blockhistorie (vorhanden, 6.3a) mit beiden Fassungen und Wortdiff, Knöpfe „Diese Fassung nehmen“
  (für jede Seite). Die Wahl ist eine neue Version mit beiden als Basis; der Konflikt gilt als
  gelöst, auf allen Geräten.
- Titel- und Personenkonflikte analog am Titel bzw. Feld.
- Liste „Konflikte“ (Befehlspalette, Sync-Seite) mit allen offenen, Klick springt hin.
- Ausstehende Löschabfragen (4.6) erscheinen als Meldung beim Eintreffen und in derselben Liste.
- Nichts davon blockiert die Arbeit.

### 11. Sicherheit und Datenschutz

- Notizen verlassen das Gerät nur verschlüsselt und nur zu gekoppelten Geräten.
- Kein Lauschen, solange Sync aus ist. Fremde Verbindungen werden vor jedem Datenaustausch
  abgewiesen; Versuche erscheinen im Sync-Status (ohne Benachrichtigungsflut).
- Endgültig Gelöschtes hinterlässt nur Kennungen (Grabsteine).
- Ein gekoppeltes Gerät kann jedes andere endgültig entfernen (U4); der Datensatz trägt keine
  Unterschrift. Abhilfe für ein zu Unrecht entferntes Gerät ist „Neu koppeln“ (neuer Schlüssel).
- ARCHITECTURE 6.9 (Agenten) und der Abschnitt Sicherheit in SECURITY.md werden ergänzt.

### 12. Prüfung und Vollabgleich (Wunsch des Nutzers, 21.12.2026)

Ziel: Der Nutzer kann sich jederzeit vergewissern, dass beide Geräte wirklich denselben Stand haben,
und Weile repariert Abweichungen selbst, soweit möglich.

- **Was verglichen wird:** pro Objekt (Dokument, Person, Kalender-Abo, Konflikt, Grabstein,
  Löschabfrage) ein Prüfwert über (a) den **aktuellen Stand** (Titel, Zeitpunkt, Art, Blöcke in
  Reihenfolge, bzw. Personendaten) und (b) die **Menge der Versionen** (`uid` + `rev`), also auch die
  Historie. Dazu die Liste der Anhänge (Hash) samt der Frage, ob die Datei vorhanden ist.
  Abgeleitetes (Suchindex, Links, Tags, Aufgaben) wird nicht verglichen, es entsteht lokal aus dem
  Verglichenen. Gerätebezogenes (5) nicht.
- **Effizient:** Prüfwerte werden in Gruppen zusammengefasst (Baum über die Kennungen,
  Merkle-artig). Gleiche Wurzel = alles gleich, ein Wert genügt. Sonst steigen beide nur in die
  abweichenden Zweige ab. So kostet die Prüfung auch bei großen Bibliotheken wenig.
- **Wann:**
  - **Automatisch kurz:** nach jedem vollständigen Abgleich die Wurzel vergleichen (ein Wert).
    **Entschieden in 3a (Nutzerentscheidung U5, Abweichung):** beim Verbinden und danach erst,
    wenn 30 s lang keine Änderung kam (Entprellung). Die Wurzel wird jedes Mal über alle Objekte
    neu berechnet; beim Tippen wäre das ein voller Durchlauf je Speichern. Umgesetzt in der
    Abschlussrunde von 3a: erster Vergleich nach dem ersten vollständigen Abgleich der Sitzung,
    danach erst, wenn die Vektoren 30 s lang unverändert abgeglichen bleiben.
    **3b (R21, R23):** Findet er einen Unterschied, folgt von selbst eine Prüfung mit Reparatur, höchstens
    eine in 10 Minuten; gemeldet wird erst, was danach bleibt. Beide Geräte erfahren das Ergebnis.
  - **Automatisch gründlich:** einmal täglich, wenn verbunden, der ganze Baum.
  - **Von Hand:** Sync-Seite → „Jetzt vollständig prüfen“, mit Ergebnis „Alles gleich: 1.234 Notizen,
    56 Personen, 789 Anhänge, geprüft um 14:32“ oder einer Liste der Abweichungen.
- **Im Hintergrund (3b, Nutzerentscheidung V3):** Alle Prüfungen lesen über eine eigene Verbindung und
  sperren die Bibliothek nicht (gemessen: 0,8 bis 1,1 s bei 5.000 Notizen mit langer Historie). Verglichen
  wird nur bei gleichem Versionsvektor; Prüfwerte werden nicht zwischengespeichert.
- **Reparatur in Stufen, automatisch bis Stufe 2:**
  1. **Nachsenden:** Für abweichende Objekte schicken sich beide Geräte **alle** Versionen dieser
     Objekte erneut, unabhängig vom gemerkten Stand (behebt verlorene oder ausgelassene Pakete).
     Fehlende Anhänge werden erneut angefordert, beschädigte (Hash stimmt nicht) ersetzt.
  2. **Erneut prüfen.** Gleich → erledigt, Hinweis im Sync-Status („3 Abweichungen repariert“).
  3. **Bleibt eine Abweichung,** ist das ein Fehler in Weile, kein Bedienfehler. Meldung mit den
     betroffenen Notizen und für jede die Wahl „Stand von <Gerät> übernehmen“: Der gewählte Stand
     wird auf beiden Geräten zur neuen aktuellen Version; der bisherige bleibt in der Historie,
     es geht also nichts verloren. Dazu ein Diagnose-Export (nur Kennungen, Prüfwerte, Versionen,
     kein Inhalt) für einen Fehlerbericht.
- **Vollabgleich:** Sync-Seite → „Alles neu abgleichen“: wie Stufe 1, aber für die ganze
  Bibliothek (alle Versionen aller Objekte, alle Anhänge), danach vollständige Prüfung. Ohne
  Datenverlust, nur langsamer; gedacht, wenn der Nutzer einer Prüfung nicht traut oder nach einem
  Absturz mitten im Abgleich.
- **Letztes Mittel** bleibt das Neu-Beitreten (9): Ein Gerät übernimmt den Stand des anderen
  vollständig, mit Sicherung vorher.
- Lokal läuft vor jeder gründlichen Prüfung `PRAGMA integrity_check` auf beiden Seiten; ist eine
  Datenbank beschädigt, wird nicht abgeglichen (sonst verteilt sich der Schaden), sondern auf die
  Wiederherstellung aus der Sicherung verwiesen.

## Abweichungen in Etappe 3a (Stand 21.12.2026, umgesetzt)

Plan: `docs/superpowers/plans/2026-12-21-sync-etappe-3a-netzkern.md`. Die Abschnitte oben tragen
die Einzelheiten; hier die Abweichungen von der ursprünglichen Fassung im Überblick.

1. **Etappe 3 ist geteilt.** 3a (Netzkern, Crate `weile-sync`, läuft vollständig in Tests über
   `127.0.0.1`): Kopplung, TLS, Sitzung, Beitritt per Schnappschuss, Anhänge, Prüfung mit
   Reparatur Stufe 1–2, Knoten mit Status und Wiederverbinden. 3b (eigener Plan): mDNS, Seite
   „Sync“, Status in der Kopfzeile, Schlüssel im Schlüsselbund, Port-Einstellung, Systemhinweise,
   Einbindung in `src-tauri`. Ab 3b ist Sync für den Nutzer verwendbar, nicht schon ab 3a.
2. **Kopplungscode mit Festlegung** (siehe 7, Kopplung).
3. **TLS 1.3 mit festgenagelten Schlüsseln, nicht Noise** (siehe 7, Verbindung).
4. **Kalender-Abos, Termin-Notizen, `mail_imports`, `reminders_sent` schon in 3a** (Spec 4.10 in
   Etappe 2/3, 4.11 in Etappe 5): sonst entstünde für denselben Termin auf dem zweiten Gerät eine
   zweite Notiz. Kalender-Abos werden **zeilenweise** (höherer HLC gewinnt) zusammengeführt;
   von mehreren nicht entfernten Abos derselben Adresse ist das mit dem kleinsten unveränderlichen
   `(created_at, id)` kanonisch (nicht der HLC: er ändert sich bei jeder Bearbeitung, eine
   Umbenennung darf die Identität nicht kippen). Termin-Notizen sind eine Vereinigung
   unveränderlicher Zeilen; kommt dieselbe Termin-Notiz von zwei Geräten unter verschiedenen
   `row_uid`, bleiben beide Zeilen (der Protokolleintrag deckt sie), beim Lesen zählt eine.
   Mengen (`mail_import`, `reminder`, `attachment`) sind unveränderlich (`rev` immer 1) und stehen
   vollständig in `sync_set_records`; `reminders_sent`-Zeilen bleiben auch nach dem Löschen der
   Notiz (Mengen wachsen nur).
5. **R9 entschieden: unerfüllbare Wünsche merken**, keine Schonfrist. Liefert keine verbundene
   Gegenstelle zu einem gewünschten Objekt etwas Neues, steht es mit dem Fingerabdruck seiner
   Versionen in `sync_unservable` und wird erst wieder gewünscht, wenn sich die Versionen ändern
   (Verlust entsteht nur, wenn jemand ausdrücklich „Endgültig löschen“ wählte).
   **Nachtrag 22.12.2026:** Nach „Behalten“ fragt ein Gerät ein Objekt auch dann an, wenn unter den von
   der Löschung gedeckten Protokollnummern welche fehlen (`objects_to_request`): Eine beim Eintreffen
   verworfene oder vom Paketstrom übersprungene Version, auf die keine andere verweist, ist sonst
   nicht zu bemerken. Jede gekoppelte Gegenstelle wird je Lücke höchstens einmal gefragt, auch eine,
   die erst später kommt; wer gefragt wurde, steht in derselben Spalte. Sind noch nicht alle gefragt
   und wird die Notiz erneut endgültig gelöscht, endet `known` des Grabsteins vor der ersten
   fehlenden Nummer: Eine nie gesehene Bearbeitung führt so zur Löschabfrage (4.6), selten auch
   eine unnötige. Eigene Nummern des löschenden Geräts zählen nicht, Lücken nur dann nicht, wenn sie
   sicher von vor dem Anlegen stammen: bis zum genauen `hlc` der ersten Version oder, wenn diese
   fortgeschrieben wurde, vor der Millisekunde ihres `valid_from`. **Grenze:** Ist C mit B nur über A verbunden und bekommt A die Version erst, nachdem
   C dort gefragt hat, holt sie erst die Prüfung (12); C weiß dann auch beim erneuten Löschen nichts von ihr.
   **Nachtrag 23.12.2026:** Ebenso, wenn das Ziel überhaupt schon einmal gelöscht wurde (ein anderes Gerät kann
   „Behalten“ geantwortet haben, ohne dass es hier bekannt ist) oder eine Basis der Notiz fehlt (der Paketstrom
   überspringt, was der Absender schon gelöscht hat, sein Grabstein kommt später). Ist der Grabstein noch nicht da und
   nennt keine Version das Übersprungene, bleibt es unbemerkt.
   **Reihenfolge nach „Behalten“:** Fehlt einem Gerät die Historie der Blockreihenfolge, zeigt es die Blöcke nach
   Kennung. Speichert es darin, gilt diese Reihenfolge nur, bis die echte ankommt; neue Blöcke stehen dann hinter
   ihrem vorherigen Nachbarn. Verschiebungen aus dieser Zeit gehen verloren, Inhalte nie.
   Grenze: Bricht die Verbindung noch einmal ab, bevor die Historie da ist, kann die Reihenfolge durcheinander bleiben.
6. **`gc_attachments` im Verbund** (`gc_attachments_synced`) löscht nur direkt nach einem
   vollständigen Abgleich mit allen gekoppelten Geräten (beide Richtungen bestätigt), sonst nichts
   (4.8: „erst nach vollständigem Abgleich“). **Umgesetzt (U7):** Der Knoten ruft es auf, sobald
   jede gekoppelte, nicht entfernte Gegenstelle in einer abgeglichenen Sitzung den aktuellen
   eigenen Versionsvektor bestätigt hat und selbst nichts gemeldet hat, was hier noch fehlt
   (`Ack` trägt dafür den Vektor des Empfängers); sonst bleibt es vorgemerkt. Gesucht wird nur,
   wenn seit dem letzten Lauf etwas endgültig gelöscht wurde.
7. **Beitreten:** Kopplung im Beitrittsmodus (`Hello.joining`, keine Bibliothekskennung), danach
   eine festgenagelte Sitzung nur für `SnapshotReq`; Schnappschüsse gibt es nie über die
   Kopplungsverbindung. A streicht die gerätelokalen Einstellungen (`library::DEVICE_SETTINGS`,
   z. B. `quickTaskShortcut`), B behält seine eigenen. B schließt vor dem Ersetzen die bisherige
   Bibliothek (Platzhalter im gemeinsamen `Mutex<Store>`), danach steht die neue Bibliothek im
   selben `Mutex`; bei Fehler wird die alte wieder geöffnet (Tausch, Ersetzen und Wiederöffnen in
   einem Schritt; scheitert auch das Wiederöffnen, meldet `join` „Bibliothek nicht verfügbar“ und
   der Platzhalter nimmt keine Schreibzugriffe an). `join` koppelt unter einer neuen `deviceId`
   und schreibt sie vor dem Ersetzen in `device.json` (Parameter `config_dir`, U6). A prüft vor dem
   Schnappschuss und vor jedem Stück, ob B inzwischen entfernt wurde. Obergrenze des
   Schnappschusses 8 GiB.
   Die Sicherung „vor Sync“ heißt mit den **letzten** 8 Hex-Zeichen der Geräte-ID (UUIDv7 beginnt
   mit einem Zeitstempel, gleichzeitig angelegte Geräte kollidierten sonst).
8. **Kopplung mit schon bekannter Geräte-ID und anderem Fingerabdruck wird abgewiesen** (erst
   entfernen): `device_id` ist der Ursprung im Änderungsprotokoll, eine Übernahme würde die
   `seq`-Ordnung verderben. Gleicher Fingerabdruck aktualisiert den Eintrag.
9. **Prüfung und Reparatur laufen über die Sitzung** (`check_now`, `resync_all`): Zeitgrenze 60 s,
   pausiert, solange Anhänge vorankommen (Nutzerentscheidung U1); gründlich automatisch höchstens
   einmal je 24 h (`sync_peers.last_check`); kurzer Wurzelvergleich beim Verbinden und nach 30 s
   Ruhe (U5, statt nach jedem vollständigen Abgleich).
   Reparatur importiert nur Einträge bis zum eigenen Vektor und hebt `sync_seq` nie an
   (`import_repair`); fehlende Versionen werden auch dann neu eingespielt, wenn der Vektor sie
   schon deckt. Reparatur Stufe 3 („Stand von <Gerät> übernehmen“) und die Oberfläche folgen mit
   Etappe 4.
10. **Weitere Zusätze:** Kann ein Gerät Einträge nicht mehr liefern (endgültig gelöscht), schickt
    es ein Paket ohne Einträge, dessen `covers` den Rest nennt. Eine Antwort auf `Want` wird in
    mehrere `Objects`-Rahmen unter der Rahmengrenze geteilt; passt eine einzelne Version nicht,
    antwortet die Gegenstelle mit `Error { too_large }` und der Wunsch wird nicht gemerkt. Pro
    Gegenstelle höchstens eine Sitzung (bei Gleichzeitigkeit gewinnt die Verbindung des Geräts mit
    der kleineren Kennung); höchstens 16 Verbindungen vor dem Ende des TLS-Handshakes, höchstens
    eine Kopplung zugleich; Wiederverbinden mit Wartezeit 1, 2, 4 … 60 s; abgewiesene Versuche
    werden nur gezählt (`rejected_attempts`).

## Abweichungen in Etappe 3b (Stand 22.12.2026, umgesetzt)

Plan: `docs/superpowers/plans/2026-12-21-sync-etappe-3b-app.md`. Die Abschnitte oben tragen die
Einzelheiten; hier der Überblick. Mit dem Plan vom Nutzer freigegeben:

1. **Nur in DEV und TEST** (9; folgt aus V1). In PROD lauscht nichts, und es gibt keine Ansicht.
2. **Kopplung nur nach „Gerät hinzufügen“,** 5 Minuten lang, eine (7).
3. **Die Warnung „wird ersetzt“ steht vor dem Codevergleich** (9).
4. **Zwei Wege:** Beitreten und Wieder verbinden (9).
5. **Lebenszeichen** gegen tote Verbindungen (7).
6. **Verlassen meldet sich ab** (9).
7. **„Wird von <Gerät> geladen …“** erst in Etappe 4 (4.8).
8. **Konflikte und Löschabfragen** nur als Zahl (10).

**Entscheidungen des Nutzers:** V1 Schutz offener Notizen erst in Etappe 4 (6). V2 Pause und Verlassen
getrennt (9). V3 Prüfungen im Hintergrund, ohne Sperre und ohne Merken von Prüfwerten (12).

**Bei der Umsetzung entschieden** (R-Nummern wie in `docs/ARCHITECTURE.md` und `docs/OPEN_ITEMS.md`; was
nur den Bau betraf, fehlt hier):

- **R1** Lebenszeichen ohne Antwort (7). **R2** Ein gescheiterter Beitritt nimmt die Kopplung mit `leave`
  zurück (9).
- **R8** Teildateien von Anhängen, die noch gebraucht werden, überstehen den Neustart.
- **R12** Gerätekennung je Bibliothek, mit Höchststand in `device.json` (1). **R13** hingenommen: Eine
  Bibliothek, die zwei Installationen abwechselnd öffnen, verliert jedes Mal ihre Kopplung.
- **R14–R16** Schlüssel je Bibliothek und Gerätekennung, neuer Schlüssel nur mit neuer Kennung und nie
  still, solange Gegenstellen da sind (7). **R17** hingenommen: Zwei gleich neue, nie bearbeitete
  Kopien teilen sich Kennung und Schlüssel, bis eine geändert wird.
- **R21, R23** Die kurze Prüfung repariert selbst, und beide Geräte kennen das Ergebnis (12).
- **R22** Eigene Adressen über `if-addrs` (7).
- Außerdem: Texte entstehen immer auf dem Gerät, das sie zeigt; über die Leitung geht nur die Art eines
  Fehlers. Die Sicherung „vor Sync“ kommt in den Ordner, den der Nutzer für Sicherungen gewählt hat; ist
  er nicht erreichbar, wird nichts ersetzt. Die alte Bibliothek erfährt von einem Beitritt nichts, bis
  sie ersetzt wird.

## Abweichungen in Etappe 4 (Stand 24.12.2026)

1. **Weiterschreiben löst einen Konflikt nicht auf** (4.1). Eine Bearbeitung löst bei offenem Konflikt je
   geändertem Feld nur die Fassungen ab, die den angezeigten Wert tragen; entschieden wird durch Wählen oder durch
   Löschen des Blocks. Eine Ausnahme gibt es nicht: Auch wer das Häkchen der unterlegenen Fassung zurücknimmt,
   behält den Textkonflikt.
2. **Zusammengeführt wird nach Herkunft** (4.1, 4.4, 4.7). Je Feld zählt, welche Version den Wert eingeführt hat,
   nicht, in welcher er steht. Wer ein Feld nicht anfasst, überstimmt darin niemanden, auch bei drei Geräten und
   wenn neben anderen Fassungen weitergeschrieben wird. Einzelheiten: `docs/ARCHITECTURE.md` 6.21a.
3. **Ein wiederhergestellter Block ist neu eingegeben** (4.2). Wird das Löschen rückgängig gemacht oder der Block
   neu geschrieben, während das andere Gerät ihn änderte, ohne davon zu wissen, stehen bei verschiedenen Werten
   beide zur Wahl. Hingenommen: ein Konflikt mehr als nötig, dafür nie ein stiller Verlust.
   Wer einen Block mit offenem Konflikt löscht, entscheidet ihn für alle Geräte. Antwortet das andere
   „Behalten“, bleiben nur die Fassungen, die es selbst geschrieben hat, ohne vom Löschen zu wissen. Macht der Löschende es rückgängig und steht der
   Block genau so wieder da wie beim Löschen, ist auch der Konflikt mit derselben Auswahl wieder da, auf allen
   Geräten. Jede andere Eingabe (etwa zugleich umgefärbt) gilt als neu geschrieben und entscheidet. Ebenso,
   wenn hier eine der gelöschten Fassungen fehlt oder inzwischen anders lautet. Eine Frage „gelöscht oder geändert“, die
   beim Löschen offen war, kommt nicht wieder: Das Löschen hat sie entschieden.
4. **Mit gekoppelten Geräten entstehen mehr Fassungen.** Zusammengefasst wird nur, was dieselben Felder ändert
   („abhaken, dann tippen“ gibt zwei). Sonst wäre nicht zu erkennen, was ein anderes Gerät schon kannte. Ohne
   Kopplung bleibt die Historie wie bisher.
5. **Hingenommen:** Eine veraltete Kopie eines Textes, den das andere Gerät gerade weiterschreibt, kann gelten,
   aber immer als Konflikt markiert. Geben beide Geräte unabhängig denselben Wert ein, während eines
   zusammenfasst, kann eine spätere Änderung ohne Markierung gelten.
6. **Eine Aktion kann mehrere Fassungen schreiben** (2, 4.1), je abgelöster Fassung eine: wenn die geänderten
   Felder aus verschiedenen Fassungen kommen, bei Papierkorb und Zurückholen, beim Wählen und beim „Behalten“,
   und solange eine Basis hier noch fehlt (sonst schriebe die Aktion einen vorläufigen Wert fest).
   Fassungen, die danach gleich wären, löst eine gemeinsam ab; sonst verdoppelte sich ihre Zahl mit jedem Austausch.
   Kommen sie getrennt an, steht bis zur letzten höchstens ein Konflikt mehr da.
7. **Wählen entscheidet nur, was die Zeile nennt** (4.1, 4.4). Bei Titel und Personenfeld bekommt jede Fassung mit
   einem anderen Wert den gewählten; Konflikte um andere Felder bleiben. Ein Block hat eine Zeile, die Wahl
   entscheidet ihn ganz. Gleiche Fassungen stehen einmal zur Wahl und werden zusammen entschieden.
8. **„Behalten“** (4.2) hebt nur das Löschen auf und ändert nichts am Block. Sind mehrere Fassungen strittig, steht
   ihr Konflikt danach zur Wahl; vorher zeigt die Zeile nur die Löschung.
9. **Neue Regeln nach einem Update:** Weile merkt sich die Nummer der Regeln, nach denen zusammengeführt wurde
   (Einstellung `merge_rule`). Ist sie älter oder fehlt sie, wird beim Öffnen und nach dem Zurückspielen einer
   Sicherung einmalig neu zusammengeführt. Scheitert das, geht die Bibliothek mit dem bisherigen Stand auf.
10. **Speichern mit Ausgangsstand** (6): Der Editor sagt, welche Fassungen er kannte. Was er geändert hat, gilt; eine
    ihm unbekannte andere Fassung desselben Felds bleibt wählbar, auch wenn sie nur zurücknimmt, was er auch eingab (nicht
    beim Titel). Was er in einer Speicherung zusammen mit einem strittigen Feld ändert, steht in derselben Fassung, auch
    wenn es schon so dastand. Eine Eingabe wird nie abgewiesen:
    Stünde sie nach dem Zusammenführen nicht da, gibt eine Version ohne Basen sie neu ein (Einzelheiten in
    `docs/ARCHITECTURE.md` 6.21a).
11. **Fehlende Anhänge** (4.8): Statt „Wird von <Gerät> geladen …“ steht da, dass die Datei fehlt, und nur, was sicher ist:
    dass gerade Dateien geladen werden, oder dass sie kommt, falls sie auf dem anderen Gerät liegt. Ob es sie hat, weiß Weile
    nicht. Kommt sie an, erscheint sie sofort.
12. **Mehrere Notizen zum Termin** (4.10): Der Hinweis nennt die Zahl und steht in der Kopfzeile, auch ohne Kopplung.
13. **Der Editor wird nicht neu geladen** (6), sondern blockweise nachgeführt, frühestens eine Sekunde nach dem letzten
    Tastendruck. Nur Änderungen aus der Aufgabenliste dieses Geräts kommen ohne Pause. Cursor, Scrollstand und „Rückgängig“ für eigene Eingaben bleiben. Die Personenseite macht dasselbe je Feld. Zwei Fenster
    mit derselben Notiz auf einem Gerät folgen denselben Regeln; der Hinweis heißt dann „In einem anderen Fenster geändert“.
14. **Eigener Dialog statt Blockhistorie** (10): Er zeigt alle Fassungen mit Gerät, Uhrzeit und Unterschieden. Gewählt wird je Stelle,
    nicht je Feld. Ob die andere Fassung danach noch zu sehen ist, sagt er je nach Art der Stelle; ein gelöschter Block, ein
    Titel oder eine Liste sind es nicht immer.
15. **Konflikte im Papierkorb** werden nicht gezeigt und nicht gezählt, bis die Notiz oder Person zurückgeholt ist. Sonst holte eine
    Wahl sie ungefragt zurück.
16. **Löschfrage** (4.6): Sie sagt nicht, was zuerst geschah, weil Weile es nicht weiß. Auf dem löschenden Gerät ist der Titel
    nicht mehr bekannt; die Frage sagt das und nennt den Zeitpunkt der Löschung. „Endgültig löschen“ gilt auf allen Geräten,
    womöglich auch für Änderungen, die hier noch nicht angekommen sind; das steht in der Bestätigung. Vorher wird
    gespeichert, was in diesem Fenster offen ist; scheitert das, wird nichts gelöscht. Ungespeicherter Text in einem anderen
    Notizfenster hält das Löschen nicht auf.
17. **Zweite Antwort:** Hat ein anderes Gerät oder Fenster schon entschieden, steht da „Das ist schon entschieden.“, ohne Gerät. Hat sich
    inzwischen etwas geändert, wird der neue Stand gezeigt.
18. **Zurück aus dem Papierkorb** (4.5): Eine Meldung nennt bis zu drei Titel. Ob bearbeitet oder wiederhergestellt wurde, weiß Weile nicht und
    nennt beides.
19. **Reparatur Stufe 3** (12) entfällt vorerst (Entscheidung des Nutzers V4). Meldung, Diagnose und neues Beitreten bleiben.
20. **Erinnerungen auf jedem Gerät** (4.10, 5; Entscheidung des Nutzers vom 24.12.2026): Was erinnert wurde, gilt nur für das Gerät,
    das es zeigte. Jedes erinnert einmal je Fälligkeit, auch wenn ein anderes es schon tat. `reminders_sent` wächst nur noch
    durch ältere Versionen und bringt niemanden sonst zum Schweigen. Beim Update und beim Beitritt gilt das Vorhandene als erinnert.
21. **PROD** folgt nicht mit dieser Etappe, sondern erst nach dem Test mit echten Geräten (`docs/SYNC_TESTING.md`).

## Abweichungen in Etappe 5 (Stand 25.12.2026)

1. **Welche Einstellungen geteilt sind** (5): das Zeitfenster der Seitenleiste (im Code `contextWindowHours`), die Uhrzeit für ganztägige
   Aufgaben, dazu die eigenen E-Mail-Adressen und ausgeblendete Namensvorschläge. Ansichten (Graph, Aufgaben, Timeline)
   bleiben je Gerät.
2. **Erinnerungen an/aus bleibt je Gerät** (Entscheidung des Nutzers W1, 24.12.2026). Geteilt ist nur die Uhrzeit.
3. **Je Schlüssel gilt die spätere Änderung.** Listen haben einen Schlüssel je Eintrag: Was zwei Geräte unabhängig ergänzen, bleibt beides.
   Entfernt heißt `null`, die Zeile bleibt.
4. **Bestand:** Wann ein alter Wert entstand, ist nicht bekannt. Haben zwei gekoppelte Geräte verschiedene, gilt der des Geräts mit der größeren
   Kennung; Listen werden vereinigt. Die Uhrzeit 09:00 wird nicht übernommen, weil sie die Vorgabe ist: Eine bewusst gewählte
   09:00 verliert gegen die Uhrzeit des anderen Geräts.
5. **Schema 19** (8): Das Protokoll prüft die erlaubten Arten in der Datenbank. Bis beide Geräte aktualisiert sind, ruht der Abgleich. Haben beide
   dieselbe Versionsnummer, sagt die Meldung, wer den älteren Stand hat.
6. **Ungültige Einstellungen** einer fehlerhaften Gegenstelle lassen das ganze Paket scheitern; der Abgleich mit ihr hält mit einer Meldung an.
7. **„Auf beiden lassen“** (5, Mail-Eingang): Die Frage lässt das zu, für verschiedene Postfächer. Wer es wählt, sieht in den Einstellungen
   weiter, dass das andere Gerät auch abholt.
8. **Ausschalten wirkt erst nach dem Abgleich.** Bis dahin holt das andere Gerät weiter ab. Holen beide dieselbe Mail ab, bevor sie sich
   abgeglichen haben, entstehen zwei Notizen; `mail_imports` verhindert das erst danach.
9. **Meldung statt Rückfrage auf dem anderen Gerät:** Dort steht „Der Mail-Eingang ist hier jetzt aus …“. Server, Benutzername, Absender und
   Passwort bleiben, sie verlassen das Gerät nie. Geteilt ist nur, welches Gerät abholt.
10. **Kein gekoppeltes Gerät mehr:** Ein Ausschalten von anderswo gilt dann nicht, der Mail-Eingang läuft weiter. Sonst holte niemand mehr ab.
11. **Nur direkt gekoppelte Geräte** werden genannt und lassen sich ausschalten.
12. **PROD** folgt auch mit dieser Etappe nicht (`docs/SYNC_TESTING.md`).

## Etappen (Vorschlag, jede für sich testbar und auslieferbar)

1. **Fundament, unsichtbar:** `deviceId`, HLC, `uid`/`origin_device`/`hlc`/`rev`/`bases` an allen
   Versionen, `sync_changes`, kein Coalescing über fremde Versionen. Keine sichtbare Änderung.
2. **Zusammenführen ohne Netz:** Export/Import von Änderungspaketen zwischen zwei Stores in Tests
   (Ordner als Test-Transport), alle Regeln aus 4 außer Anhängen, Konflikttabelle, Grabsteine.
   Personen kommen schon hier mit (feldweise wie Dokument-Metadaten; ursprünglich Etappe 5).
   Eigenschaftsbasierte Tests: zufällige Bearbeitungen auf zwei Stores, Austausch in zufälliger
   Reihenfolge → identischer Stand (Konvergenz) und keine verlorene Version. Prüfwerte und Baum
   (12) entstehen hier mit, weil die Tests sie zum Vergleich der Stores ohnehin brauchen.
3. **Netz** (geteilt, siehe „Abweichungen in Etappe 3a“: 3a Netzkern erledigt, 3b mDNS,
   Oberfläche, Schlüsselbund, erledigt am 22.12.2026, nur DEV und TEST): Finden, Kopplung,
   verschlüsselte Verbindung, Einschalten/Beitreten mit Schnappschuss,
   Status, Versionsprüfung, Anhänge, Prüfung mit Reparatur Stufe 1–2 und „Jetzt vollständig
   prüfen“ / „Alles neu abgleichen“.
4. **Oberfläche für Konflikte und Löschabfragen**, offener Editor (erledigt am 24.12.2026, nur DEV und TEST).
5. **Rest von „alles“:** Kalender-Abos (Personen schon in Etappe 2), Einstellungen, Erinnerungen,
   Mail-Eingang-Regel (erledigt am 25.12.2026, nur DEV und TEST).

Ab Etappe 3 ist Sync verwendbar (mit Notizen und Anhängen), aber nur in Testversionen; in der
normalen App erst nach dem Test mit echten Geräten.

## Risiken

- **Divergenz durch Fehler im Zusammenführen** ist das Hauptrisiko. Gegenmittel: deterministische
  Regeln, Eigenschaftstests (Etappe 2), und im Betrieb Prüfung und Reparatur (12): Weichen Geräte
  nach vollständigem Abgleich ab, repariert Weile das oder meldet es, statt es zu verschweigen.
  Grenze: Ein Fehler, der auf **beiden** Geräten denselben falschen Stand erzeugt, fällt beim
  Vergleich nicht auf; dagegen helfen nur die Tests.
- **Uhren:** HLC macht die Reihenfolge robust; eine stark falsche Systemuhr verfälscht aber, welche
  Fassung „später“ ist. Weichen die Uhren beim Verbinden um mehr als einige Minuten ab, Hinweis (Etappe 3). **Etappe 2:** Ein Paketeintrag mit Uhr mehr als 1 Tag in der Zukunft lässt das ganze Paket scheitern (Fehler mit Gerätename, nichts wird eingespielt); bis 1 Tag zieht die eigene Uhr nach.
- **macOS-Erlaubnis für das lokale Netz:** Entwickler berichten von Abfragen, die nicht erscheinen,
  und Rechten, die nach Updates oder Neustarts verloren gehen (Apple Developer Forums). Nicht
  verifiziert mit Weile; braucht einen Test auf echter Hardware mit signiertem Build. **3b:** Nach Apple
  TN3179 erkennt macOS Programme an ihrer Signatur; bei nur ad hoc signierten ist das unzuverlässig, die
  Erlaubnis kann also nach jedem Update erneut nötig sein.
- **Größe des ersten Abgleichs** (Anhänge bis 512 MB je Datei): gestückelt, wiederaufnehmbar,
  Fortschritt anzeigen.
- **Schema-Migrationen** müssen künftig die Sync-Felder mitführen; Versionen nur gleich synchron.

## Dem Builder überlassen

- Konkrete Bibliotheken (mDNS, TLS/Noise, Schlüsselbund – `keyring` ist schon vorhanden), Wire-
  Format (z. B. JSON-Zeilen oder CBOR), Paketgrößen.
- Ob die Strukturzusammenführung auf dem vorhandenen ID-Baum oder einer abgeleiteten Darstellung
  arbeitet, solange 4.3 und Konvergenz gelten.
- Wie der Editor Neuladen ohne Eingabeverlust umsetzt (6).
- Genaue Texte der Oberfläche (Deutsch und Englisch, wie üblich).
- Regel für `gc_attachments` im Verbund (4.8), innerhalb der Vorgabe „nichts löschen, was noch
  gebraucht werden kann“.

## Entscheidungen des Konzepts (nicht ausdrücklich vom Nutzer)

- `deviceId` außerhalb der Datenbank.
- Fremde Versionen werden nie coalesct; eigene schon, auch nach dem Senden (Revisionen, 2).
- Block-`props` pro Schlüssel getrennt von `content` zusammengeführt (Abhaken + Textänderung ist
  kein Konflikt).
- Löschabfrage auf beiden Geräten, die erste Antwort gilt.
- Grabsteine tragen den Versionsvektor des löschenden Geräts und bleiben für immer.
- Nie befüllte Dokumente werden nicht übertragen.
- Protokoll für beliebig viele Geräte (Weiterleiten), ausgefeilt für zwei.
- `deviceId` im Namen der Sicherungen.
- Reihenfolge-Konflikte und Konflikte bei Zeitpunkt/Art werden nicht markiert; Titel und
  Personenfelder schon.
- Block gelöscht gegen bearbeitet: Bearbeitung gewinnt vorläufig, markiert mit Wahl.
- Mail-Eingang nur auf einem Gerät, mit Rückfrage beim Einschalten.
- Sicherung wiederherstellen nimmt das Gerät aus dem Verbund.
- Synchronisierte Einstellungen: nur `contextWindow` und `reminders` (seit Etappe 5 mehr, siehe dort).
- Kopplung per Code-Vergleich auf beiden Geräten; manuelle Adresse als Rückfall.
