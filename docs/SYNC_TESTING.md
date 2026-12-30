# Sync prüfen: Windows-PC und MacBook

Stand 25.12.2026 (Etappe 5). Das Wichtigste ist: Beide Geräte dürfen **dieselbe Notiz gleichzeitig**
bearbeiten. Was sich nicht zusammenführen lässt, legt Weile dir zur Wahl vor (Schritte 12 und 14 bis 17).

Neu in Etappe 5: Einige **Einstellungen** sind auf beiden Geräten gleich, und beim **Mail-Eingang** fragt Weile,
welches Gerät ihn abholen soll (Teil E, Schritte 20 bis 23).

Geprüft ist bisher nur auf einem Linux-Rechner: mit automatischen Tests und mit zwei echten
Weile-Fenstern in einem nachgebauten Netz. Was unter „Zu sehen“ steht, ist auf Windows und macOS noch
**nicht** gesehen worden. Hier geht es deshalb um das, was nur deine beiden Rechner zeigen: das echte
Netz, Firewall und Systemabfragen, die Schlüsselbunde, Ruhezustand, echte Fenster und Tastaturen.

- **Kurzer Durchgang:** nur die dreizehn Schritte mit **★**, in dieser Reihenfolge (ohne Etappe 5 zwölf, siehe Teil A).
  Dafür brauchst du vorher Teil A.
- **Voller Durchgang:** alles der Reihe nach. Was etwas trennt oder löscht, steht am Ende.
- Kreuze unter **Gesehen** an, was stimmte, und schreibe dazu, was anders war. Eine Abweichung ist
  auch dann nützlich, wenn es am Ende doch ging.
- **Fehlt irgendwo ein Text, den du getippt hast,** ist das die wichtigste Meldung von allen: Schritt,
  Uhrzeit und den fehlenden Text notieren, auch wenn er in der Historie der Notiz steht.

In der Anleitung ist der **PC** das Gerät, dessen Notizen bleiben, und das **MacBook** das, das
beitritt.

---

## Teil A: Vorbereiten

### Zuerst lesen: am besten mit einer Testbibliothek

**Empfohlen ist der TEST-Build mit einer eigenen Testbibliothek.** Willst du trotzdem mit der normalen App und deinen echten Notizen
testen, lies zuerst „In PROD testen“ weiter unten. Drei Gründe dagegen:

1. Auf echten Rechnern ist das gleichzeitige Bearbeiten noch nie gelaufen. Genau das prüfst du hier.
2. Diese Version hebt eine Bibliothek beim Öffnen auf Schema 21 (mit dem Canvas: 20, mit Etappe 5: 19, mit Etappe 4: 18). Weile 0.2.0 und ältere können sie
   danach nicht mehr öffnen.
3. Steht in einer Notiz „Nicht gespeichert – erneut versuchen“, fragt Weile vor dem Beenden und vor dem
   Schließen des Notizfensters. Auf Windows und macOS ist das noch nicht ausprobiert, und beim Abmelden
   oder Herunterfahren fragt es nie. Klicke vorher darauf, bis „Gespeichert“ dasteht.

Der TEST-Build („Weile Test“, im Fenstertitel „Weile (TEST)“) hat eigene Ordner und fasst deine
echte Bibliothek von sich aus nicht an. Zwei Dinge musst du dafür lassen:

- Öffne in „Weile Test“ unter „Speicherort“ **nie** den Ordner deiner echten Bibliothek.
- Benutze für diesen Test **nicht** die Scripts zum Selbstbauen (`scripts/macos-build-from-source.sh`
  und `scripts/windows-build-from-source.ps1`). Sie bauen die PROD-Version: Sie öffnet deine **echte**
  Bibliothek und hebt sie auf das neue Schema.

### TEST-Build besorgen

**Alle Schritte brauchen den TEST-Build, und zwar auf beiden Rechnern denselben Stand.** Gebaut wird aus **`main`**.
Etappe 5 ist dort enthalten.

**Hat dein Build Etappe 5?** Das siehst du in „Weile Test“, auf jedem Rechner für sich: „Einstellungen“ → „Kalender“ →
„Meine E-Mail-Adressen“. Trage in das Feld `zz@example.org, aa@example.org` ein, in dieser Reihenfolge, und klicke auf
„Hinzufügen“.

- `aa@example.org` steht **oben**: Etappe 5 ist enthalten. Sie sortiert die Adressen.
- `zz@example.org` steht **oben**: Etappe 5 fehlt. Dann lass Teil E weg; alles andere gilt genauso.

Entferne beide Adressen danach wieder mit „×“. Standen dort schon andere, zählt nur, welche der beiden weiter oben steht.

Ein „Weile Test“ vom ersten Durchgang (Etappe 3b) reicht nicht: Darin überschreibt eine offene Notiz noch, was vom
anderen Gerät kommt. Den alten erkennst du in der Ansicht „Sync“ am Satz „Bearbeite dieselbe Notiz nicht auf beiden
Geräten gleichzeitig“.

**Erst beide Rechner aktualisieren, dann weitermachen.** Mit den gespeicherten Links ist es Schema 21, das Canvas hat 20, Etappe 5 hat 19, Etappe 4 hat 18. Haben die
Rechner verschiedene, gleichen sie nicht ab. In der Ansicht „Sync“ steht dann auf beiden „Abgleich mit … ruht:
verschiedene Weile-Versionen“ und darunter, welcher Rechner ein Update braucht. Die Versionsnummer hilft dabei nicht,
sie ist auf beiden dieselbe. Es geht nichts verloren: Was du inzwischen schreibst, kommt nach dem Update an.
Verbinde bis dahin keine Geräte neu.

**Weg 1: fertige Installer von GitHub.** Dafür musst du bei GitHub angemeldet sein, mit einem Konto, das in dieses
Repository schreiben darf; ohne das fehlt der Knopf *Run workflow*. Im Browser im Repository auf *Actions*, links auf *Bundle*, rechts auf
*Run workflow*. Unter *Use workflow from* `main` stehen lassen, „Umgebung“ auf `test` lassen, dann der grüne Knopf
*Run workflow*. Nach dem Lauf liegen unten auf seiner Seite
`weile-test-Windows` und `weile-test-macOS` zum Herunterladen, jeweils als ZIP-Datei. Entpacke sie zuerst (unter
Windows: Rechtsklick → „Alle extrahieren …“).

- Windows: die `.exe` starten. Warnt SmartScreen, „Weitere Informationen“, dann „Trotzdem ausführen“.
- Mac: `.dmg` öffnen, „Weile Test“ nach „Programme“ ziehen, starten. macOS weigert sich beim ersten
  Mal; dann in den Systemeinstellungen unter „Datenschutz & Sicherheit“ erlauben.

**Weg 2: selbst bauen,** wo nicht signierte Downloads gesperrt sind. Gebraucht werden Git, Rust ab 1.94,
Node.js 22 und unter Windows die Visual Studio Build Tools mit C++, auf dem Mac die Xcode Command Line
Tools. Welches Rust da ist, zeigt `rustc --version`; ist es älter, hilft `rustup update stable`. Nimm
einen eigenen Ordner, nicht `weile-src`. Gibt es ihn vom letzten Mal schon, lass die Zeile mit `git clone`
weg.

Mac (Terminal):

```bash
git clone https://github.com/weile-io/weile.git ~/weile-test-src
cd ~/weile-test-src
git fetch
git switch main
git pull
npm ci
npx tauri build --bundles app
mkdir -p ~/Applications
ditto "target/release/bundle/macos/Weile Test.app" "$HOME/Applications/Weile Test.app"
open "$HOME/Applications/Weile Test.app"
```

Windows (PowerShell):

```powershell
git clone https://github.com/weile-io/weile.git "$env:USERPROFILE\weile-test-src"
cd "$env:USERPROFILE\weile-test-src"
git fetch
git switch main
git pull
npm.cmd ci
npx.cmd tauri build --bundles nsis
explorer target\release\bundle\nsis
```

Danach die Datei `Weile Test_…-setup.exe` in dem Ordner starten.

Der Zusatz `--config src-tauri/tauri.prod.conf.json` darf **nicht** vorkommen, sonst wird es PROD.
Starte die App auf dem Mac immer über Finder, Dock oder `open`, nicht die Programmdatei direkt im
Terminal: Was im Terminal läuft, darf laut Apple immer ins lokale Netz, und Schritt 3 wäre wertlos.

### Frisch anfangen

Hast du „Weile Test“ früher schon benutzt, beende es ganz (`Strg`/`⌘` + `Q`) und benenne seinen Ordner
um:

- Windows: `%APPDATA%\io.weile.desktop.test`
- Mac: `~/Library/Application Support/io.weile.desktop.test`

**Vergewissere dich, dass der Name auf `.test` endet.** Ohne diese Endung ist es deine echte Bibliothek.

### In PROD testen

Der Sync ist auch in der normalen App („Weile“) da, ausgeschaltet, bis du ihn einschaltest. Der sichere Weg bleibt der
TEST-Build: Er enthält denselben Sync und zeigt dieselben Fehler, ohne deine Notizen zu berühren. Willst du trotzdem gleich
in PROD testen, gilt dieser Abschnitt statt „TEST-Build besorgen“ und „Frisch anfangen“.

**Das ist anders als mit einer Testbibliothek:**

- **Die Notizen auf dem Gerät, das beitritt (hier das MacBook), werden ersetzt.** Sie stehen danach nur noch in der Sicherung.
  Was es nur dort gibt und bleiben soll, überträgst du vorher auf den PC. Hat das MacBook die wichtigeren Notizen, vertausche
  in der ganzen Anleitung die Rollen.
- **Schon der erste Start stellt die Bibliothek auf Schema 21 um,** auch wenn du den Sync nie einschaltest. Ältere Versionen
  öffnen sie dann nicht mehr.
- Fehler und Löschungen kommen auf dem anderen Gerät genauso an. Der Sync ist keine Sicherung.

**1. Vorher sichern, auf beiden Geräten, bevor du die neue Version startest.** Beende Weile ganz (am Mac `⌘` + `Q`, unter
Windows über das Symbol neben der Uhr → „Beenden“). Kopiere dann den ganzen Ordner und die bisherige App:

Mac (Terminal):

```bash
mkdir ~/weile-vor-sync
ditto "$HOME/Library/Application Support/io.weile.desktop" ~/weile-vor-sync/bibliothek
ditto "$HOME/Applications/Weile.app" ~/weile-vor-sync/Weile.app   # oder /Applications/Weile.app
```

Windows (PowerShell):

```powershell
mkdir "$env:USERPROFILE\weile-vor-sync"
Copy-Item -Recurse "$env:APPDATA\io.weile.desktop" "$env:USERPROFILE\weile-vor-sync\bibliothek"
Copy-Item "$env:USERPROFILE\weile-src\.installers\Weile-current-setup.exe" "$env:USERPROFILE\weile-vor-sync\Weile-alt-setup.exe"
```

- Hast du Weile unter Windows nicht mit dem Script gebaut, fehlt die letzte Datei. Lege dann den Installer, mit dem du es
  installiert hast, selbst in den Ordner.
- Nennt „…“ → „Speicherort“ einen anderen Ordner, kopiere auch diesen; dort liegt dann die Bibliothek.
- Sieh nach, dass in der Kopie `weile.db` und, falls du Anhänge hast, `attachments` liegen.
- Die Kopie der **App** ist wichtig: Einen fertigen Installer für 0.2.0 gibt es auf GitHub nicht, und „0.2.0“ steht auch in
  allen späteren Ständen, obwohl sie verschiedene Datenbanken schreiben. Nur die App, die du bisher benutzt hast, passt
  sicher zu deiner Kopie.

**2. PROD-Build besorgen, auf beiden Geräten denselben Stand.** Eines von beiden:

- **Fertige Installer:** wie unter „TEST-Build besorgen“, Weg 1, aber „Umgebung“ auf `prod`. Die Dateien heißen
  `weile-prod-Windows` und `weile-prod-macOS`. Ein Release entsteht dabei nicht.
- **Selbst bauen:** mit `scripts/macos-build-from-source.sh` und `scripts/windows-build-from-source.ps1` (README, „Building from
  source“). Sie bauen PROD aus `main`, installieren und starten es. Einen anderen Zweig nehmen sie mit `--ref ZWEIG` am Mac und
  `-Ref ZWEIG` unter Windows.

**3. Was du in den Schritten anders machst:**

- Statt „Weile Test“, `weile-test.exe` und „Weile (TEST)“ steht überall „Weile“, `weile.exe` und „Weile“. Der Ordner heißt
  `io.weile.desktop`, ohne `.test`; benenne ihn **nicht** um.
- Mach den **kurzen Durchgang** (★) und **lass die Schritte 9, 31, 32 und 33 weg:** Sie ändern deine Sicherungsordner, spielen
  eine Sicherung zurück oder verschieben die Bibliothek.
- Schritt 10: Es steht deine wirkliche Zahl von Notizen da. Stimmt die **Richtung** nicht, brich ab.
- Schritt 16: Lösche nur die beiden dafür angelegten Notizen endgültig.
- Schritt 22: Holt dein Weile schon Mails aus einem echten Postfach ab, lass ihn weg.
- Danach aufräumen: nur die Testnotizen löschen. Den Ordner `io.weile.desktop` und die Einträge im Schlüsselbund lässt du.
  `weile-vor-sync` behältst du, bis alles einige Wochen gut lief.

**Zurück zur bisherigen Version.** Immer auf **beiden** Geräten, sonst passen sie nicht mehr zusammen. Alles, was du seit der Kopie
geschrieben hast, fehlt dann; hebe die neue Bibliothek deshalb auf:

1. Notizen, die du noch brauchst, vorher als Text herauskopieren. Weile auf beiden Geräten ganz beenden.
2. Den Ordner `io.weile.desktop` in `io.weile.desktop-neu` umbenennen und die Kopie `bibliothek` an seine Stelle legen, mit dem
   Namen `io.weile.desktop`. Lag die Bibliothek an einem anderen Speicherort, dort genauso.
3. Die alte App zurückholen: am Mac `Weile.app` aus `weile-vor-sync` an den alten Platz legen, unter Windows `Weile-alt-setup.exe`
   ausführen. Erst dann starten.

**Kopie vergessen?** Weile legt vor der Umstellung selbst eine Sicherung an, `weile-…-vor-migration….db` im Ordner für die Backups. Sie
bleibt mindestens 30 Tage. Beende Weile, nimm im Ordner der Bibliothek `weile.db`, `weile.db-wal` und `weile.db-shm` heraus (aufheben)
und lege eine Kopie der Sicherung als `weile.db` hinein. `attachments` bleibt, wo es ist. Die alte App brauchst du auch hier.

**Alte App nicht mehr da?** Dann musst du sie bauen, und zwar passend zum alten Schema. In einem eigenen Klon `git checkout 0a2fb22`
(Version 0.2.0, Schema 11), `ec35aaa` (Stand vom 21.12.2026, Schema 15), `11698ee` (24.12.2026, Schema 18), `1cdac45` (26.12.2026, Schema 19) oder `bc2baa2` (26.12.2026, Schema 20), danach `npm ci` und
`npx tauri build --config src-tauri/tauri.prod.conf.json`. Kennt der gebaute Stand das Schema nicht, startet er nicht und ändert
nichts. Eine Meldung siehst du dabei vielleicht nicht: Unter Linux beenden sich diese alten Stände ohne ein Wort (Windows und macOS
nicht ausprobiert). Ein neuerer der vier öffnet auch eine ältere Bibliothek.

Ausprobiert ist der Rückweg unter Linux mit der ganzen App 0.2.0 (`0a2fb22`, TEST-Build): Die Kopie und auch die Sicherung „vor
Migration“ ließen sich öffnen, die umgestellte Bibliothek nicht; sie blieb unverändert. Auf Windows und macOS ist er **nicht** ausprobiert.

### Testnotizen anlegen

- **PC:** etwa zehn Notizen, darunter eine mit einem Foto, eine mit einer PDF-Datei, ein Thema und eine
  Person. Dazu eine Notiz „Großer Anhang“ mit einer Datei von mehreren hundert MB (höchstens 512 MB),
  für Schritt 10. (Im kurzen Durchgang kannst du sie weglassen.)
- **Für die Schritte 12 bis 17:** am PC eine Notiz „Gemeinsam“ mit fünf kurzen Absätzen. Lege dir außerdem
  eine große Datei (mehrere hundert MB, höchstens 512) und ein kurzes Video zurecht.
- **Mac:** drei Notizen „Mac alt 1“ bis „Mac alt 3“. Sie verschwinden beim Beitritt; das ist der Test.

Beide Rechner im selben WLAN oder Netz, kein Gast-WLAN. Unter Windows muss das Netz als „Privates
Netzwerk“ eingestellt sein (Einstellungen → Netzwerk und Internet → Eigenschaften der Verbindung).

---

## Teil B: Einschalten und finden

### 1. TEST-Build läuft

- **Tun:** Auf beiden „Weile Test“ starten. Unter „…“ → „Speicherort“ nachsehen, unter „…“ → „Sync“
  auch.
- **Zu sehen:** Fenstertitel „Weile (TEST)“, der Ordner enthält `io.weile.desktop.test`. Die Ansicht
  „Sync“ gibt es, der Zustand ist „Sync ist aus“. In der Kopfzeile ist kein Sync-Zeichen. Gab es bis
  hierher eine Abfrage zu Netz oder Firewall, notiere das: Es dürfte keine geben.
- **Gesehen:** PC ☐  Mac ☐  ______________________________

### ★ 2. Windows: einschalten, Firewall-Abfrage

- **Tun:** Am PC „Weile Test“ starten, oben rechts „…“ → „Sync“, dort „Sync einschalten“.
  Fragt Windows, ob die App in Netzwerken kommunizieren darf, mindestens „Private Netzwerke“ erlauben.
- **Zu sehen:** Die Abfrage erscheint und nennt „Weile Test“ oder `weile-test.exe`. Danach „Wartet auf
  ein anderes Gerät“, in der Kopfzeile ein Zeichen.
- **Gut zu wissen:** Laut Microsoft legt Windows Sperrregeln an, wenn du ablehnst oder keine
  Administratorrechte hast, egal was du anklickst. Dann findest du „Weile Test“ unter „Windows Defender
  Firewall mit erweiterter Sicherheit → Eingehende Regeln“ und musst die Sperre dort löschen oder
  ändern.
- **Gesehen:** ☐  Text der Abfrage: ______________________________

### ★ 3. Mac: einschalten, Abfrage „Lokales Netzwerk“

- **Tun:** Am Mac „Weile Test“ starten, „…“ → „Sync“ → „Sync einschalten“, die Abfrage erlauben.
- **Zu sehen:** Ab macOS 15 die Abfrage zum lokalen Netzwerk, mit „Weile Test“ und dem Satz „Weile
  gleicht deine Notizen direkt mit deinen anderen Geräten im lokalen Netz ab. / Weile syncs your notes …“.
  Kommt eine Abfrage zum Schlüsselbund, „Immer erlauben“ wählen und notieren. Danach steht „Weile Test“
  in den Systemeinstellungen unter „Datenschutz & Sicherheit → Lokales Netzwerk“ und ist eingeschaltet.
- **Gut zu wissen:** Der Build ist nur ad hoc signiert. Laut Apple erkennt macOS eine solche App nach einem
  Update womöglich nicht wieder. Installierst du später einen neueren TEST-Build, notiere, ob beide
  Abfragen noch einmal kommen.
- **Kommt keine Abfrage,** notiere die macOS-Version und ob „Weile Test“ in der Liste steht.
- **Gesehen:** ☐  macOS-Version: ________  Schlüsselbund gefragt: ja / nein

### ★ 4. Die Geräte finden sich

- **Tun:** Auf beiden die Ansicht „Sync“ offen lassen, bis zu einer Minute warten.
- **Zu sehen:** Auf beiden „Im Netz gefunden: …“ mit dem Namen des anderen Geräts.
- **Wenn nicht:** Nach 15 Sekunden erscheint eine Prüfliste. Beende „Weile Test“ am Mac ganz und starte es
  neu: Fand die erste Suche vor deiner Erlaubnis statt, hat macOS sie womöglich verworfen. Hilft auch
  das nicht, weiter mit Schritt 6; Sync geht auch ohne Suche.
- **Gesehen:** PC findet Mac ☐  Mac findet PC ☐  nach etwa ____ Sekunden

### 5. Ohne „Gerät hinzufügen“ kommt niemand hinein

- **Tun:** Am PC „Gerät hinzufügen“ **nicht** drücken. Am Mac „Mit einem Gerät verbinden …“ → PC
  auswählen → „Verstanden“ → „Weiter“.
- **Zu sehen:** Am Mac: Der PC nimmt gerade keine Verbindung an, dort zuerst „Gerät hinzufügen“ drücken;
  dazu „Auf diesem Gerät hat sich nichts geändert.“ Am PC erscheint nichts. Dialog schließen.
- **Gesehen:** ☐  ______________________________

### 6. Adresse von Hand, und ein abgelehnter Code

- **Tun:** Am PC „Gerät hinzufügen“. Die Adresse, die dort steht, am Mac unter „Mit einem Gerät
  verbinden …“ → „Adresse von Hand eingeben“ eintippen, „Beitreten“ lassen, weiter bis zum Code. Dann am
  Mac „Nein, abbrechen“.
- **Zu sehen:** Die angezeigte Adresse ist die richtige (vergleiche mit den Netzwerkeinstellungen von
  Windows). Beide zeigen einen sechsstelligen Code. Nach dem Ablehnen sagen beide, dass nichts verbunden
  wurde; die drei Mac-Notizen sind noch da.
- **Gesehen:** ☐  angezeigte Adresse: ____________  richtig: ja / nein

### 7. Dasselbe mit eingeschaltetem VPN

- **Tun:** Falls du ein VPN benutzt: am PC einschalten und Schritt 6 wiederholen. Dann am PC aus- und am
  Mac einschalten und Schritt 6 noch einmal wiederholen. Danach VPN auf beiden aus.
- **Zu sehen:** Die erste angezeigte Adresse ist weiter die aus deinem WLAN, nicht die des VPN; weitere
  stehen in Klammern. Manche VPN sperren das lokale Netz ganz; dann ist „antwortet nicht“ richtig.
- **Gesehen:** ☐  VPN-Programm: ____________  erste Adresse: ____________

---

## Teil C: Beitreten

### 8. Beenden, während der Code dasteht

- **Tun:** Am PC „Gerät hinzufügen“, am Mac verbinden bis zum Code. Dann am Mac Weile ganz beenden
  (`⌘` + `Q`) und neu starten.
- **Zu sehen:** Am PC verschwindet der Code mit einem Hinweis. Am Mac ist alles wie vorher: drei Notizen,
  Sync an, kein gekoppeltes Gerät.
- **Gesehen:** ☐  ______________________________

### 9. Eigene Sicherungsordner am Mac wählen

- **Tun:** Am Mac unter „Backups“ als Ordner für die Backups einen neuen, leeren Ordner wählen und dazu
  einen zweiten neuen, leeren als „Zweiten Sicherungsort“. Eine Notiz per Rechtsklick in einem eigenen Fenster öffnen. Unter
  „Einstellungen → KI-Agenten“ den Zugang einschalten. Hast du ein Testpostfach, dazu den Mail-Eingang.
- **Zu sehen:** Nichts Besonderes. Schritt 10 schaut nach, was daraus wurde.
- **Gesehen:** ☐

### ★ 10. Beitreten, mit Anhängen und Warnung zur Richtung

- **Tun:** Am PC „Gerät hinzufügen“. Am Mac „Mit einem Gerät verbinden …“ → PC. Lies die Warnung, dann
  „Verstanden“ → „Weiter“. Vergleiche den Code und bestätige auf **beiden** „Stimmt überein“.
- **Steht der PC nicht in der Liste** (die Suche in Schritt 4 ging nicht), am Mac wieder „Adresse von Hand
  eingeben“ und die Adresse vom PC neu eintippen; aus Schritt 6 ist sie nicht gemerkt.
- **Zu sehen, nacheinander:**
  1. Am Mac: beim PC „Die Notizen bleiben.“, beim Mac „3 Notizen werden ersetzt.“ Vor „Verstanden“ geht
     „Weiter“ nicht.
  2. Derselbe Code auf beiden. Darunter steht am PC, dass die Notizen dort bleiben und die am Mac
     ersetzt werden, und am Mac das Gegenstück. Ist eines der Fenster versteckt oder verdeckt, kommt es
     nach vorn (bitte einmal so ausprobieren).
  3. Am Mac Fortschritt, dann „Weile lädt neu …“ und die Notizen vom PC. Foto und PDF öffnen sich.
  4. Der Hinweis, dass die alte Bibliothek unter „Backups“ als „vor Sync“ steht. Sie steht dort
     wirklich, und in dem Ordner, den „Backups“ als „Ort“ nennt, liegt eine Datei mit `vor-sync` im
     Namen. Nur wenn du Schritt 9 gemacht hast: Das ist der Ordner von dort, und eine Kopie liegt am
     zweiten Sicherungsort.
  5. Nur wenn du Schritt 9 gemacht hast: Das Notizfenster hat sich geschlossen, der Zugang für
     KI-Agenten ist wieder an.
  6. Auf beiden „Abgeglichen mit … · gerade eben“.
- **Voller Durchgang, mit „Großer Anhang“:** Am Mac steht „Noch … Anhänge werden geladen: … MB von … MB“,
  am PC „Überträgt Anhänge …“. Jetzt Weile am Mac ganz beenden und neu starten. Die Notizen vom PC
  sind da, Sync ist an, die fehlenden Dateien kommen nach. Der Hinweis aus Punkt 4 erscheint dann
  nicht, die Sicherung gibt es trotzdem.
- **Gut zu wissen:** Beendest du Weile am Mac früher, solange noch die Bibliothek geladen wird, bleibt
  am Mac alles beim Alten. Am PC kann dann aber ein Eintrag des Macs stehen bleiben, ohne dass es
  jemand sagt; entferne ihn dort und fange von vorn an.
- **Gesehen:** 1 ☐  2 ☐  3 ☐  4 ☐  5 ☐  6 ☐  beim Beenden: ☐  ____________________

### 11. Änderungen gehen in beide Richtungen

- **Tun:** Am PC eine Notiz „Vom PC“ schreiben und schließen, am Mac eine „Vom Mac“ mit einem Foto. Dann am
  Mac eine Notiz vom PC ergänzen, am PC eine löschen, am Mac eine Person ändern.
- **Erinnerungen:** Zwei Aufgaben anlegen, beide in fünf Minuten fällig. Nach drei Minuten am Mac die eine abhaken.
- **Zu sehen:** Alles ist nach wenigen Sekunden drüben, auch das Foto und die Löschung (Papierkorb). An die offene Aufgabe
  erinnern beide Geräte, jedes einmal; an die abgehakte keines.
- **Gesehen:** PC → Mac ☐  Mac → PC ☐  nach etwa ____ Sekunden  Erinnerung: PC ☐  Mac ☐  keine zur abgehakten ☐

### ★ 12. Gleichzeitig in derselben Notiz tippen

- **Tun:** Die Notiz „Gemeinsam“ auf **beiden** öffnen. Am PC in den ersten Absatz schreiben und
  gleichzeitig am Mac in den vierten, je ein bis zwei Sätze. Dann eine Sekunde nichts tun. Danach noch einmal,
  und am Mac dabei einen Buchstaben mit Akzent über die gehaltene Taste (`e` halten, `é` wählen) und ein
  Emoji eingeben (Mac: Globus-Taste oder `ctrl` + `⌘` + Leertaste, Windows: `Windows` + `.`).
- **Zu sehen:** Etwa eine Sekunde nach deinem letzten Tastendruck erscheint der Text vom anderen Gerät in
  der offenen Notiz, ohne Neuladen. Oben rechts steht kurz „Auf <Name des anderen Geräts> geändert“. Dein
  Cursor bleibt, wo er war, die Seite springt nicht, und dein eigener Text ist vollständig. Am Ende steht
  auf beiden dasselbe. Mit `Strg`/`⌘` + `Z` nimmst du nur deine eigenen Eingaben zurück.
- **Gesehen:** PC ☐  Mac ☐  Cursor bleibt ☐  Akzent und Emoji ☐  Rückgängig ☐  ____________________

### 13. Prüfen lassen

- **Tun:** Am PC unter dem Mac „Jetzt vollständig prüfen“, danach einmal „Alles neu abgleichen“.
- **Zu sehen:** „Alles gleich: … Notizen, … Personen, … Anhänge, geprüft um …“, auf dem Mac dasselbe
  Ergebnis. Während der Prüfung kannst du schreiben, ohne dass es stockt.
- **Gesehen:** ☐  ______________________________

### ★ 14. Großer Anhang, während die Notiz offen ist

- **Tun:** „Gemeinsam“ auf beiden offen lassen. Am PC ein Foto, eine PDF-Datei, das Video und die große
  Datei ans Ende der Notiz ziehen. Am Mac währenddessen weiter oben in der Notiz schreiben. Solange die große Datei
  übertragen wird, am Mac Weile ganz beenden, zehn Sekunden warten, neu starten und die Notiz öffnen.
- **Zu sehen:** Am Mac steht anstelle einer Datei, die noch fehlt, „Fehlt hier noch. Gerade werden Dateien
  von „…“ geladen …“, und „Öffnen“ geht noch nicht. Kommt sie an, erscheint sie von selbst, ohne dass die
  Zeile wegspringt, in der du schreibst. Nach dem Neustart geht es von selbst weiter. Am Ende sind Foto
  und PDF in der Notiz zu sehen, die große Datei lässt sich öffnen, und das **Video spielt ab** und lässt
  sich vorspulen, auf beiden Rechnern. (Unter Linux ließ es sich in der Notiz nicht abspielen.)
- **Gesehen:** Hinweis ☐  erscheint von selbst ☐  Neustart ☐  Video PC ☐  Video Mac ☐  Dauer etwa ____

---

## Teil D: Zwei Fassungen und Löschfragen

„Pausieren“ in der Ansicht „Sync“ steht hier für „die Geräte sind gerade nicht verbunden“.

### ★ 15. Dieselbe Stelle auf zwei Geräten geändert

- **Tun:** Am PC unter „…“ → „Sync“ „Pausieren“ ankreuzen. In „Gemeinsam“ auf beiden den **dritten** Absatz
  verschieden ändern, dazu nur am PC den ersten und nur am Mac den fünften. Pause beenden, warten, bis beide
  „Abgeglichen“ zeigen, und „Gemeinsam“ wieder öffnen.
- **Zu sehen:** Die Änderungen am ersten und fünften Absatz stehen auf beiden, ohne Frage. Am dritten ist
  rechts eine Markierung, oben in der Notiz steht „1 Stelle auf zwei Geräten geändert“ mit „Ansehen“ (in einem
  schmalen Fenster nur ein Knopf „1 Stelle“), am Zeichen in der Kopfzeile eine 1. „Ansehen“ öffnet einen Dialog
  mit beiden Fassungen, mit Gerät und Uhrzeit; Unterschiede sind hervorgehoben.
- **Und dann:** Den Dialog schließen und am PC in dem Absatz noch ein Wort tippen: Die Frage bleibt. Dann auf **einem**
  Gerät wieder „Ansehen“ und bei der Fassung **ohne** „Wird gerade gezeigt“ „Diese Fassung nehmen“. (Nach dem
  Tippen kann bei beiden Fassungen „Dieses Gerät“ stehen.)
- **Zu sehen:** Nach wenigen Sekunden steht auf beiden die gewählte Fassung, und Markierung, Zeile und Zahl sind auf
  beiden weg. Die andere Fassung steht in der Historie der Notiz.
- **Gesehen:** Frage auf beiden ☐  Wahl gilt auf beiden ☐  Historie ☐  ____________________

### ★ 16. Endgültig gelöscht und zugleich geändert

- **Tun:** Zwei Notizen „Bleibt“ und „Geht“ anlegen, in jede etwas schreiben und warten, bis sie auf beiden sind.
  Am PC „Pausieren“. Am PC beide in den Papierkorb legen und unter „…“ → „Papierkorb“ „Endgültig löschen …“, am Mac
  in beiden etwas ergänzen. Pause beenden.
- **Zu sehen, unten im Fenster:** auf beiden eine Meldung mit dem Knopf „Ansehen“: „2 Notizen oder Personen
  wurden auf einem Gerät endgültig gelöscht und unabhängig davon geändert. Du entscheidest, was bleibt.“
  Ist es nur eine Notiz, steht am Mac „„Bleibt“ wurde auf … endgültig gelöscht. Unabhängig davon wurde hier etwas
  geändert.“ und am PC „Eine Notiz, die du hier endgültig gelöscht hast, wurde unabhängig davon auf … geändert. Ihr
  Titel ist hier nicht mehr bekannt; auf dem anderen Gerät steht er in derselben Frage.“, dazu der Zeitpunkt der
  Löschung. Es geht kein Dialog von selbst auf.
- **Zu sehen, unter „Sync“:** „Ansehen“ in der Meldung führt dorthin. Unter „Zu entscheiden“ stehen beide Fragen, jede mit
  „Behalten“ und „Endgültig löschen …“. Hier noch nichts wählen.
- **Und dann:** Am Mac „Bleibt“ öffnen. Oben in der Notiz steht „Behalten oder löschen?“ mit „Ansehen“ (in einem
  schmalen Fenster nur ein Knopf „Löschfrage“). „Ansehen“ öffnet einen Dialog; dort „Behalten“. Dann „Geht“
  öffnen, „Ansehen“ → „Endgültig löschen …“ → „Ja, endgültig löschen“.
- **Zu sehen:** „Bleibt“ ist auf beiden da, mit der Ergänzung vom Mac. „Geht“ gibt es nirgends mehr; am Mac steht in
  der noch offenen Notiz, dass sie endgültig gelöscht wurde. Am PC sagt unten eine Meldung, was entschieden wurde, ohne die
  Titel („Behalten: eine Notiz.“). („Behalten: …“ verschwindet nach acht Sekunden von selbst.) Die Zahl am Zeichen ist weg.
- **Gesehen:** Frage PC ☐  Frage Mac ☐  „Bleibt“ auf beiden ☐  „Geht“ weg ☐  ____________________

### ★ 17. Notiz in einem eigenen Fenster

- **Tun:** Am PC in „Gemeinsam“ oben auf „…“ → „In neuem Fenster öffnen“, am Mac im Hauptfenster. Schritt 12
  kurz wiederholen, dann Schritt 15 (nur den dritten Absatz) und im Notizfenster wählen. Danach im Notizfenster ein Wort
  tippen und das Fenster sofort schließen. Das Fenster noch einmal öffnen, ein Wort tippen, sofort in das Hauptfenster
  klicken und Weile mit `Strg`/`⌘` + `Q` beenden; wieder starten. Noch zweimal ein Wort tippen und sofort beenden: einmal
  mit `Strg`/`⌘` + `Q`, während das Notizfenster vorn ist, einmal über das Symbol neben der Uhr (am Mac in der
  Menüleiste) mit „Beenden“. Am Mac dasselbe mit vertauschten Rollen.
- **Zu sehen:** Alles wie im Hauptfenster: Text vom anderen Gerät kommt an, die Frage und der Dialog erscheinen. Foto
  und PDF sind zu sehen, „Öffnen“ geht. Jedes Mal ist das zuletzt getippte Wort da. Dauert das Beenden länger als einen
  Moment, steht in den Fenstern „Weile wird beendet …“, und sie nehmen nichts mehr an.
- **Gesehen:** PC ☐  Mac ☐  Wort nach dem Schließen ☐  nach dem Beenden: Hauptfenster ☐  Notizfenster ☐  Symbol ☐  ____________________

### 18. Papierkorb und Personen

- **Tun:** Eine Notiz auf beiden öffnen. Am Mac darin schreiben, ohne aufzuhören, am PC sie in den Papierkorb
  legen. Danach eine Person auf beiden öffnen, am PC die Firma und am Mac die Position eintragen, gleichzeitig.
- **Zu sehen:** Die Notiz kommt zurück, und am PC steht „„…“ ist aus dem Papierkorb zurück: auf … geändert
  oder wiederhergestellt.“ mit „Öffnen“. Bei der Person stehen beide Angaben auf beiden.
- **Gesehen:** Notiz zurück ☐  Person ☐  ____________________

### 19. Zwei Notizen zu einem Termin

- **Tun:** Nur wenn du einen Kalender abonnieren magst: auf einem Gerät unter „Einstellungen → Kalender“ hinzufügen und warten,
  bis das andere die Termine zeigt (dort „Jetzt abrufen“; von selbst dauert es bis zu einer halben Stunde). Am PC „Pausieren“, auf
  beiden zum selben Termin eine Notiz anlegen und etwas hineinschreiben, Pause beenden.
- **Zu sehen:** In beiden Notizen steht oben ein Knopf „Termin: 2“, egal wie breit das Fenster ist. Er öffnet ein Menü
  mit der anderen Notiz; ein Klick darauf öffnet sie.
- **Gesehen:** ☐  ______________________________

---

## Teil E: Einstellungen und Mail-Eingang

Nur mit Etappe 5 auf beiden Rechnern; woran du sie erkennst, steht in Teil A.

### ★ 20. Dieselben Einstellungen auf beiden

- **Tun:** „Gemeinsam“ auf beiden öffnen. Am PC in der Seitenleiste neben „Zeitlich nah“ den Zeitraum ändern. Dann auf beiden
  die „Einstellungen“ öffnen. Am Mac unter „Aufgaben“ die Uhrzeit bei „Ganztägige Aufgaben um“ ändern und das Feld verlassen, am
  PC unter „Kalender“ bei „Meine E-Mail-Adressen“ eine Adresse hinzufügen. Danach am Mac den Haken „Bei Fälligkeit einer Aufgabe
  benachrichtigen“ umstellen.
- **Zu sehen:** Zeitraum, Uhrzeit und Adresse stehen nach wenigen Sekunden auch auf dem anderen Gerät, ohne dass du etwas
  neu öffnest. Der Haken gilt nur am Mac; am PC bleibt er, wie er war. Stell ihn danach zurück.
- **Gesehen:** Zeitraum ☐  Uhrzeit ☐  Adresse ☐  Haken nur am Mac ☐  ____________________

### 21. Einstellungen ohne Verbindung geändert

- **Tun:** Am PC „Pausieren“. Auf **jedem** Gerät eine andere eigene E-Mail-Adresse hinzufügen und am PC die aus Schritt 20
  entfernen. Am PC die Uhrzeit auf 07:15 stellen, eine Minute später am Mac auf 06:45. Pause beenden.
- **Zu sehen:** Auf beiden stehen beide neuen Adressen, die entfernte ist weg. Es gilt überall die spätere Änderung, also 06:45.
- **Gesehen:** Adressen ☐  Uhrzeit ☐  ____________________

### 22. Mail-Eingang: nur ein Gerät holt ab

- **Vorher:** Nur mit einem Testpostfach. Nimm **nie** dein echtes: Weile arbeitet den ganzen Posteingang ab. Beide Geräte sind
  verbunden. Hast du den Mail-Eingang in Schritt 9 am Mac eingerichtet, nimm dort zuerst unter „Einstellungen → Mail-Eingang“ den
  Haken „Mails abrufen“ weg und klicke auf „Speichern“. Warte ein paar Sekunden, bis beide „Abgeglichen“ zeigen.
- **Tun, am PC:** Unter „Einstellungen → Mail-Eingang“ Server, Benutzername und Passwort des Testpostfachs eintragen, unter
  „Erlaubte Absender“ die Adresse, **von** der du gleich eine Testmail schickst. „Mails abrufen“ ankreuzen, „Speichern“. Es kommt keine
  Frage. Wieder ein paar Sekunden warten.
- **Tun, am Mac:** Dort dasselbe eintragen, auch den Absender. (Steht es aus Schritt 9 noch da, bleibt es so; das Passwort kann dann
  leer bleiben.) „Mails abrufen“ ankreuzen, „Speichern“.
- **Zu sehen:** Am Mac die Frage „„…“ holt schon Mails ab. Soll dieses Gerät das übernehmen?“ mit dem Namen des PCs. `Esc`
  schließt sie; gespeichert ist dann nichts, deine Eingaben stehen noch da.
- **Und dann:** Am Mac noch einmal „Speichern“, diesmal „Dort ausschalten“.
- **Zu sehen:** Am PC erscheint unten „Der Mail-Eingang ist hier jetzt aus: Er läuft auf einem anderen Gerät.“ Klicke dort auf
  „Einstellungen“: Der Haken ist weg; Server, Benutzername und Absender stehen noch da.
- **Eine Mail:** Schick von der erlaubten Adresse eine Mail an das Testpostfach. Klicke, sobald sie angekommen sein müsste, am Mac auf
  „Jetzt abrufen“; steht dann „0 neue Notizen“ da und gibt es die Notiz noch nicht, nach einer Minute noch einmal.
- **Zu sehen:** Aus der Mail wird **eine** Notiz, und nach ein paar Sekunden ist sie auch am PC.
- **Und zurück, während Weile am Mac geschlossen ist:** Am Mac Weile ganz beenden (`⌘` + `Q`). Am PC „Mails abrufen“ wieder ankreuzen, das
  Passwort leer lassen, „Speichern“. Auch hier kommt die Frage, mit dem Namen des Macs: „Dort ausschalten“. Darunter steht „Wird dort
  ausgeschaltet, sobald es verbunden ist.“ Dann Weile am Mac starten.
- **Zu sehen:** Kurz nach dem Verbinden erscheint die Meldung am Mac. Am PC läuft der Mail-Eingang weiter, ohne dass du das Passwort neu
  eingeben musstest.
- **Gut zu wissen:** Ist ein Gerät nicht verbunden, holt es weiter ab, bis es davon erfährt. Holen beide dieselbe Mail ab,
  bevor sie sich abgeglichen haben, wird sie zweimal zur Notiz.
- **Gesehen:** Frage ☐  Meldung PC ☐  eine Notiz ☐  Meldung Mac nach dem Start ☐  ____________________

### 23. Windows: Benutzername anders geschrieben

- **Tun:** Nur wenn der Mail-Eingang am PC läuft. Dort beim Benutzernamen nur die Groß- und Kleinschreibung ändern, zum Beispiel
  `Test@…` statt `test@…`. Das Passwort leer lassen, „Speichern“, dann „Jetzt abrufen“. Weile beenden, neu starten und noch
  einmal „Jetzt abrufen“.
- **Zu sehen:** Beide Male „Abgerufen …“. Im Feld für das Passwort steht weiter „gespeichert – leer lassen, um es zu behalten“.
  Lehnt der Mail-Server die andere Schreibweise ab, steht „Letzter Abruf fehlgeschlagen“ mit seiner Antwort da; notiere sie. Verlangt Weile
  dagegen das Passwort neu, ist das ein Fehler in Weile.
- **Gesehen:** ☐  nach dem Neustart ☐  ____________________

---

## Teil F: Alltag

### ★ 24. MacBook zuklappen, zehn Minuten

- **Tun:** Mac zuklappen. Am PC eine Notiz schreiben. Nach zehn Minuten aufklappen und nichts anfassen.
- **Zu sehen:** Am PC nach höchstens etwa einer halben Minute „… nicht erreichbar“. Nach dem Aufklappen
  auf beiden von selbst wieder „Abgeglichen“, in der Regel binnen zwei Minuten, und die neue Notiz ist
  am Mac.
- **Gesehen:** „nicht erreichbar“ nach ____ s ☐  wieder verbunden nach ____ s ☐

### 25. Anderes WLAN und zurück

- **Tun:** Den Mac in ein anderes Netz bringen (z. B. Hotspot am Telefon), dort etwas schreiben, nach ein
  paar Minuten zurück ins alte WLAN.
- **Zu sehen:** Erst „nicht erreichbar“, dann ohne Zutun wieder verbunden; die Notiz ist am PC. Fragt macOS
  noch einmal nach dem lokalen Netzwerk, notiere das.
- **Gesehen:** ☐  wieder verbunden nach ____ s

### ★ 26. Beide neu starten

- **Tun:** Beide Rechner neu starten, erst den einen, dann den anderen, „Weile Test“ öffnen.
- **Zu sehen:** Beide verbinden sich ohne Code. Keine neue Abfrage zu Firewall, Netz oder Schlüsselbund.
- **Stimmt alles überein?** Am PC „…“ → „Sync“, beim Mac „Jetzt vollständig prüfen“: „Alles gleich: …“.
- **Gesehen:** PC ☐  Mac ☐  Abfragen: ______________________________

### 27. Autostart

- **Tun:** Auf beiden „Einstellungen → Beim Anmelden starten“ einschalten, neu anmelden, Weile **nicht**
  selbst öffnen. Auf dem einen Gerät etwas ändern.
- **Zu sehen:** Weile läuft versteckt (Tray, Menüleiste) und gleicht ab. Erscheint beim Anmelden eine
  Abfrage des Schlüsselbunds, notiere sie.
- **Gesehen:** PC ☐  Mac ☐  ______________________________

### 28. Mac: Schlüsselbund gesperrt

- **Tun:** Weile am Mac ganz beenden. Im Terminal `security lock-keychain` eingeben, dann „Weile Test“
  öffnen. Fragt macOS nach dem Kennwort, zuerst **abbrechen**. Danach unter „Sync“ „Erneut versuchen“ und
  diesmal das Kennwort eingeben.
- **Zu sehen:** Weile startet auch ohne Kennwort normal, Notizen gehen auf. „Sync läuft nicht: kein
  Zugriff auf den Schlüsselbund“. Nach dem zweiten Versuch läuft Sync weiter, ohne neuen Code. Dasselbe
  gilt, wenn der Schlüsselbund beim Autostart gesperrt ist.
- **Gesehen:** ☐  ______________________________
- Unter Windows gibt es dazu nichts zu tun: Der Speicher dort ist mit der Anmeldung offen.

### 29. Pause

- **Tun:** Am PC „Pausieren“ ankreuzen, auf beiden etwas schreiben, nach einer Minute die Pause beenden.
- **Zu sehen:** In der Pause kommt nichts an, am Mac steht „nicht erreichbar“. Danach kommt alles nach,
  ohne Code.
- **Gesehen:** ☐  ______________________________

### 30. Aussehen und Sprache

- **Tun:** Die Ansicht „Sync“ und den Dialog „Mit einem Gerät verbinden …“ (bis vor „Weiter“) auf beiden
  Rechnern ansehen: hell, dunkel, Deutsch, Englisch, und einmal in einem schmalen Fenster. Dasselbe mit dem
  Dialog aus Schritt 15; dafür dort noch einmal einen Unterschied anlegen und erst am Ende wählen.
- **Zu sehen:** Alles ist lesbar, nichts abgeschnitten, das Zeichen in der Kopfzeile bricht nicht um.
- **Gesehen:** PC ☐  Mac ☐  ______________________________

---

## Teil G: Bibliothek wechseln und zurückholen

### 31. Sicherung zurückspielen und wieder verbinden

- **Tun:** Am Mac „Backups → Jetzt sichern“. Dann am Mac eine Notiz „Nach der Sicherung“ schreiben und
  warten, bis sie am PC ist. Am Mac die eben gemachte Sicherung zurückspielen. Danach am Mac „Sync
  einschalten“, am PC „Gerät hinzufügen“, am Mac „Mit einem Gerät verbinden …“ → PC → „Wieder
  verbinden“, Code vergleichen.
- **Zu sehen:** Vor dem Zurückspielen die Warnung, dass dieses Gerät den Verbund verlässt. (Bei der
  Sicherung „vor Sync“ stünde dort, dass danach nur Beitreten geht: Sie ist eine andere Bibliothek.)
  Danach fehlt die Notiz am Mac, und ein Hinweis sagt, dass Sync aus ist, mit „Sync öffnen …“. In der
  Liste steht der PC mit „Hat dieselbe Bibliothek“, es wird
  nichts ersetzt. Nach dem Verbinden ist „Nach der Sicherung“ wieder da.
- **Danach:** Am PC steht der Mac zweimal in der Liste. Den alten Eintrag (nicht verbunden) entfernen;
  der neue bleibt verbunden.
- **Mail-Eingang:** War er beim Sichern am Mac an, ist er es danach wieder, auch wenn ihn inzwischen der PC
  übernommen hatte. Schalte ihn dann auf einem der beiden aus.
- **Gesehen:** Warnung ☐  Notiz zurück ☐  alter Eintrag entfernt ☐

### 32. Zu einer anderen Bibliothek und zurück

- **Tun:** Am Mac unter „Speicherort“ „Bibliothek aus Sicherung anlegen …“, die neue in einen leeren Ordner.
  Ansehen. Dann „Andere Bibliothek öffnen …“ und die bisherige wählen.
- **Zu sehen:** In der neuen ist Sync aus, und der PC zeigt den Mac als nicht erreichbar. Zurück in der
  bisherigen verbinden sich beide von selbst wieder, ohne Code.
- **Und die Sperre:** Weile fragt nach, wenn eine Bibliothek auf einem anderen Rechner offen ist. Lege
  dafür, solange die neue offen ist, im Ordner der bisherigen eine Textdatei `weile.lock` mit dem Inhalt
  `{"host":"anderer-rechner","pid":1,"since":0}` an und öffne sie dann wie oben. Weile nennt den
  „anderen Rechner“; nach „Trotzdem öffnen“ verbinden sich beide ebenso von selbst.
- **Gesehen:** ☐  mit Rückfrage ☐  ______________________________

### 33. Bibliothek verschieben

- **Tun:** Am Mac „Speicherort → Verschieben …“ in einen neuen, leeren Ordner.
- **Zu sehen:** Sync läuft danach weiter, ohne Code.
- **Gesehen:** ☐  ______________________________

---

## Teil H: Trennen

### ★ 34. Gerät entfernen und mit neuem Schlüssel zurück

- **Tun:** Am PC beim Mac „Entfernen …“ → „Ja, entfernen“. Den Mac ansehen. Dann am PC „Gerät
  hinzufügen“ und am Mac „Wieder verbinden …“ (oder „Mit einem Gerät verbinden …“).
- **Zu sehen:** Der Mac behält alle Notizen und sagt, dass er am PC nicht mehr eingetragen ist oder aus dem
  Verbund entfernt wurde. Nach dem neuen Code sind beide wieder verbunden; ersetzt wird nichts.
- **Gesehen:** ☐  ______________________________

### 35. Neuer Schlüssel von Hand

- **Tun:** Am Mac „Sync → Erweitert → Neuen Schlüssel erzeugen …“ und bestätigen. Eine Minute warten. Dann
  am PC „Gerät hinzufügen“, am Mac „Mit einem Gerät verbinden …“ → PC → „Wieder verbinden“, Code auf
  beiden bestätigen. Am PC den alten, nicht verbundenen Eintrag des Macs „Entfernen …“.
- **Zu sehen:** Bis zum neuen Code kommt der Mac nicht mehr an den PC; dort steht „nicht erreichbar“ mit
  dem Hinweis auf einen neuen Schlüssel. Ersetzt wird nichts. Danach steht der Mac am PC zweimal, bis du
  den alten Eintrag entfernst.
- **Gesehen:** ☐  ______________________________

### 36. Verlassen, wenn der andere da ist

- **Tun:** Beide Geräte sind verbunden. Am Mac „Verbund verlassen …“ → „Ja, verlassen“.
- **Zu sehen:** Sync ist am Mac aus, die Notizen bleiben. Am PC verschwindet der Mac nach wenigen Sekunden
  von selbst.
- **Gesehen:** ☐  ______________________________

### 37. Verlassen, wenn der andere aus ist

- **Tun:** Am Mac „Sync einschalten“, am PC „Gerät hinzufügen“, am Mac „Mit einem Gerät verbinden …“ → PC →
  „Wieder verbinden“, Code auf beiden bestätigen, bis „Abgeglichen“ dasteht. Dann am PC Weile ganz
  beenden und am Mac „Verbund verlassen …“ → „Ja, verlassen“. Danach Weile am PC wieder öffnen und dort
  unter „Sync“ beim Mac „Entfernen …“.
- **Zu sehen:** Der Mac sagt, dass er den PC nicht erreichen konnte und dass du ihn dort von Hand entfernen
  sollst. Am PC steht der Mac noch in der Liste und lässt sich entfernen.
- **Gesehen:** ☐  ______________________________

---

## Wenn etwas nicht stimmt

Weile schreibt **keine Protokolldatei**. Schick stattdessen:

1. **Nummer des Schritts,** Uhrzeit, welcher Rechner, Windows- bzw. macOS-Version.
2. Den Text unter **„Einzelheiten“** in der Ansicht „Sync“ oder im Dialog, von beiden Geräten.
3. Ein **Bildschirmfoto** der Ansicht „Sync“. Achtung: Nach einer Prüfung mit Abweichungen stehen dort
   Titel von Notizen, unter „Geräte“ die Namen deiner Rechner.
4. **Fehlt Text oder steht der falsche da:** Bildschirmfotos derselben Notiz auf beiden Geräten und ihrer
   Historie. Lass die Notiz danach, wie sie ist.
5. Nach einer Prüfung mit Abweichungen: **„Diagnose speichern …“**. Die Datei `weile-sync-<Zahl>.json`
   liegt im Zielordner für Exporte (sonst „Downloads“). Sie enthält Kennungen, Prüfwerte und Zahlen,
   keinen Text, keine Titel und keine Schlüssel. Von Einstellungen steht nur der Name darin, deine E-Mail-Adressen nicht.
6. Falls es um gekoppelte oder doppelte Geräte geht: `device.json` aus dem Ordner von „Weile Test“ (siehe
   „Frisch anfangen“). Darin stehen nur Kennungen und Zähler.
7. Stürzt Weile ab: am Mac der Bericht aus „Konsole → Absturzberichte“, unter Windows der Eintrag aus
   „Ereignisanzeige → Windows-Protokolle → Anwendung“. Beide stammen vom System und können Pfade mit
   deinem Benutzernamen enthalten; sieh sie vorher durch.

**Nie schicken:** `weile.db` (auch nicht `-wal`), den Ordner `backups` mit den Sicherungen,
`attachments`, Exporte und `agent.json`. In den ersten stehen deine Notizen, in der Datenbank und in `agent.json`
(neben `device.json`, solange der Zugang für KI-Agenten an ist) auch das Token für KI-Agenten. Der
private Sync-Schlüssel steht in keiner Datei von Weile, nur im Schlüsselbund.

## Danach aufräumen

Auf beiden „Weile Test“ beenden und deinstallieren. Den Ordner `io.weile.desktop.test` (wieder: mit
`.test` am Ende) löschen, dazu die Ordner, die du für diesen Test **neu angelegt** hast (Schritte 9, 32 und 33),
und `weile-test-src`, falls du selbst gebaut hast. Einträge im Schlüsselbund heißen
`io.weile.desktop.test.sync` und (mit Mail-Eingang)
`io.weile.desktop.test.mail-inbox` und können weg.
