# Sync prüfen: Windows-PC und MacBook

Stand 22.12.2026 (Etappe 3b). Hier steht alles, was sich ohne deine beiden Rechner nicht prüfen
ließ: das echte Netz, Firewall und Systemabfragen, die Schlüsselbunde, Ruhezustand und echte
Fenster. Geprüft ist bisher nur auf einem Linux-Rechner, mit automatischen Tests und mit zwei echten
Weile-Fenstern in einem nachgebauten Netz; was unter „Zu sehen“ steht, ist auf Windows und macOS noch
**nicht** gesehen worden.

- **Kurzer Durchgang:** nur die zehn Schritte mit **★**, in dieser Reihenfolge. Dafür brauchst du
  vorher Teil A.
- **Voller Durchgang:** alles der Reihe nach. Was etwas trennt oder löscht, steht am Ende.
- Kreuze unter **Gesehen** an, was stimmte, und schreibe dazu, was anders war. Eine Abweichung ist
  auch dann nützlich, wenn es am Ende doch ging.

In der Anleitung ist der **PC** das Gerät, dessen Notizen bleiben, und das **MacBook** das, das
beitritt.

---

## Teil A: Vorbereiten

### Zuerst lesen: nur mit einer Testbibliothek

**Nimm nie deine echte Bibliothek.** Zwei Gründe:

1. Diese Version schützt offene Notizen noch nicht. Steht eine Notiz auf einem Gerät offen und du
   tippst darin weiter, überschreibt oder löscht das, was inzwischen vom anderen Gerät kam. Es steht
   dann nur noch in der Historie. Den Schutz bringt Etappe 4.
2. Diese Version hebt eine Bibliothek beim Öffnen auf Schema 18. Weile 0.2.0 und ältere können sie
   danach nicht mehr öffnen.

Der TEST-Build („Weile Test“, im Fenstertitel „Weile (TEST)“) hat eigene Ordner und fasst deine
echte Bibliothek von sich aus nicht an. Zwei Dinge musst du dafür lassen:

- Öffne in „Weile Test“ unter „Speicherort“ **nie** den Ordner deiner echten Bibliothek.
- Benutze für diesen Test **nicht** die Scripts zum Selbstbauen (`scripts/macos-build-from-source.sh`
  und `windows-build-from-source.ps1`; das zweite gibt es nur in `main`). Sie holen `main` und bauen
  die PROD-Version: Darin gibt es keinen Sync, und sie öffnet deine echte Bibliothek. Sobald dieser
  Zweig in `main` ist, hebt sie sie auch auf das neue Schema.

### TEST-Build besorgen

Beide Rechner brauchen **denselben Stand**. Ist der Sync-Zweig noch nicht in `main`, nimm überall den
Zweig `claude/eloquent-curie-suhxs3`.

**Weg 1: fertige Installer von GitHub.** Im Browser: *Actions → Bundle → Run workflow*, Zweig wählen,
Umgebung `test` lassen, starten. Nach dem Lauf liegen unten auf seiner Seite `weile-test-Windows` und
`weile-test-macOS` zum Herunterladen.

- Windows: die `.exe` starten. Warnt SmartScreen, „Weitere Informationen“, dann „Trotzdem ausführen“.
- Mac: `.dmg` öffnen, „Weile Test“ nach „Programme“ ziehen, starten. macOS weigert sich beim ersten
  Mal; dann in den Systemeinstellungen unter „Datenschutz & Sicherheit“ erlauben.

**Weg 2: selbst bauen,** wo nicht signierte Downloads gesperrt sind. Gebraucht werden Git, Rust ab 1.94,
Node.js 22 und unter Windows die Visual Studio Build Tools mit C++, auf dem Mac die Xcode Command Line
Tools. Welches Rust da ist, zeigt `rustc --version`; ist es älter, hilft `rustup update stable`. Nimm
einen eigenen Ordner, nicht `weile-src`.

Mac (Terminal):

```bash
git clone --branch claude/eloquent-curie-suhxs3 https://github.com/weile-io/weile.git ~/weile-test-src
cd ~/weile-test-src
npm ci
npx tauri build --bundles app
mkdir -p ~/Applications
ditto "target/release/bundle/macos/Weile Test.app" "$HOME/Applications/Weile Test.app"
open "$HOME/Applications/Weile Test.app"
```

Windows (PowerShell):

```powershell
git clone --branch claude/eloquent-curie-suhxs3 https://github.com/weile-io/weile.git "$env:USERPROFILE\weile-test-src"
cd "$env:USERPROFILE\weile-test-src"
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

### Testnotizen anlegen

- **PC:** etwa zehn Notizen, darunter eine mit einem Foto, eine mit einer PDF-Datei, ein Thema und eine
  Person. Dazu eine Notiz „Großer Anhang“ mit einer Datei von mehreren hundert MB (höchstens 512 MB),
  für Schritt 10. (Im kurzen Durchgang kannst du sie weglassen.)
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

- **Tun:** Am PC „Sync einschalten“. Fragt Windows, ob die App in Netzwerken kommunizieren darf,
  mindestens „Private Netzwerke“ erlauben.
- **Zu sehen:** Die Abfrage erscheint und nennt „Weile Test“ oder `weile-test.exe`. Danach „Wartet auf
  ein anderes Gerät“, in der Kopfzeile ein Zeichen.
- **Gut zu wissen:** Laut Microsoft legt Windows Sperrregeln an, wenn du ablehnst oder keine
  Administratorrechte hast, egal was du anklickst. Dann findest du „Weile Test“ unter „Windows Defender
  Firewall mit erweiterter Sicherheit → Eingehende Regeln“ und musst die Sperre dort löschen oder
  ändern.
- **Gesehen:** ☐  Text der Abfrage: ______________________________

### ★ 3. Mac: einschalten, Abfrage „Lokales Netzwerk“

- **Tun:** Am Mac „Sync einschalten“, die Abfrage erlauben.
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

### 8. Eigene Sicherungsordner am Mac wählen

- **Tun:** Am Mac unter „Backups“ einen anderen Ordner für die Backups wählen (z. B. auf dem Schreibtisch) und
  dazu einen „Zweiten Sicherungsort“. Eine Notiz per Rechtsklick in einem eigenen Fenster öffnen. Unter
  „Einstellungen → KI-Agenten“ den Zugang einschalten. Hast du ein Testpostfach, dazu den Mail-Eingang.
- **Zu sehen:** Nichts Besonderes. Schritt 10 schaut nach, was daraus wurde.
- **Gesehen:** ☐

### 9. Beenden, während der Code dasteht

- **Tun:** Am PC „Gerät hinzufügen“, am Mac verbinden bis zum Code. Dann am Mac Weile ganz beenden
  (`⌘` + `Q`) und neu starten.
- **Zu sehen:** Am PC verschwindet der Code mit einem Hinweis. Am Mac ist alles wie vorher: drei Notizen,
  Sync an, kein gekoppeltes Gerät.
- **Gesehen:** ☐  ______________________________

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
     Namen. Nur wenn du Schritt 8 gemacht hast: Das ist der Ordner von dort, und eine Kopie liegt am
     zweiten Sicherungsort.
  5. Nur wenn du Schritt 8 gemacht hast: Das Notizfenster hat sich geschlossen, der Zugang für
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

### ★ 11. Änderungen gehen in beide Richtungen

- **Tun:** Am PC eine Notiz „Vom PC“ schreiben und schließen, am Mac eine „Vom Mac“ mit einem Foto. Dann am
  Mac eine Notiz vom PC ergänzen, am PC eine löschen, am Mac eine Person ändern.
- **Zu sehen:** Alles ist nach wenigen Sekunden drüben, auch das Foto und die Löschung (Papierkorb).
- **Gesehen:** PC → Mac ☐  Mac → PC ☐  nach etwa ____ Sekunden

### 12. Eine offene Notiz warnt

- **Tun:** Am PC eine Notiz öffnen und offen lassen, einmal auch in einem eigenen Fenster. Dieselbe Notiz
  am Mac ändern.
- **Zu sehen:** Am PC der Hinweis „Auf einem anderen Gerät geändert. Schließe die Notiz und öffne sie
  neu, bevor du weiterschreibst.“ Nach dem Schließen und Öffnen steht der neue Text da. Beim
  Schreiben in einer Notiz, die sonst niemand ändert, erscheint der Hinweis **nicht**.
- **Und die Historie:** Ergänze am Mac in der am PC offenen Notiz eine Zeile und schreibe am PC gleich
  weiter. Die Zeile verschwindet (bekannt, siehe Teil A). In der Historie der Notiz gibt es auf beiden
  Rechnern einen Stand, der sie zeigt.
- **Gesehen:** Hauptfenster ☐  eigenes Fenster ☐  Zeile in der Historie ☐  ____________________

### 13. Prüfen lassen

- **Tun:** Am PC unter dem Mac „Jetzt vollständig prüfen“, danach einmal „Alles neu abgleichen“.
- **Zu sehen:** „Alles gleich: … Notizen, … Personen, … Anhänge, geprüft um …“, auf dem Mac dasselbe
  Ergebnis. Während der Prüfung kannst du schreiben, ohne dass es stockt.
- **Gesehen:** ☐  ______________________________

### 14. Beenden, während Anhänge kommen

- **Tun:** Am PC eine Notiz mit einer neuen Datei von mehreren hundert MB anlegen. Während sie
  übertragen wird, am Mac Weile ganz beenden, zehn Sekunden warten, neu starten.
- **Zu sehen:** Am PC „Überträgt Anhänge an …“, am Mac „Lädt Anhänge von …“, bis die Datei da ist. So
  lange zeigt der Anhang am Mac einen Fehler (ein „wird geladen“ gibt es
  erst ab Etappe 4). Nach dem Neustart geht es von selbst weiter; danach die Notiz schließen und neu
  öffnen, dann öffnet sich die Datei.
- **Gesehen:** ☐  Größe ____ MB, Dauer etwa ____

---

## Teil D: Alltag

### ★ 15. MacBook zuklappen, zehn Minuten

- **Tun:** Mac zuklappen. Am PC eine Notiz schreiben. Nach zehn Minuten aufklappen und nichts anfassen.
- **Zu sehen:** Am PC nach höchstens etwa einer halben Minute „… nicht erreichbar“. Nach dem Aufklappen
  auf beiden von selbst wieder „Abgeglichen“, in der Regel binnen zwei Minuten, und die neue Notiz ist
  am Mac.
- **Gesehen:** „nicht erreichbar“ nach ____ s ☐  wieder verbunden nach ____ s ☐

### ★ 16. Anderes WLAN und zurück

- **Tun:** Den Mac in ein anderes Netz bringen (z. B. Hotspot am Telefon), dort etwas schreiben, nach ein
  paar Minuten zurück ins alte WLAN.
- **Zu sehen:** Erst „nicht erreichbar“, dann ohne Zutun wieder verbunden; die Notiz ist am PC. Fragt macOS
  noch einmal nach dem lokalen Netzwerk, notiere das.
- **Gesehen:** ☐  wieder verbunden nach ____ s

### ★ 17. Beide neu starten

- **Tun:** Beide Rechner neu starten, erst den einen, dann den anderen, „Weile Test“ öffnen.
- **Zu sehen:** Beide verbinden sich ohne Code. Keine neue Abfrage zu Firewall, Netz oder Schlüsselbund.
- **Gesehen:** PC ☐  Mac ☐  Abfragen: ______________________________

### 18. Autostart

- **Tun:** Auf beiden „Einstellungen → Beim Anmelden starten“ einschalten, neu anmelden, Weile **nicht**
  selbst öffnen. Auf dem einen Gerät etwas ändern.
- **Zu sehen:** Weile läuft versteckt (Tray, Menüleiste) und gleicht ab. Erscheint beim Anmelden eine
  Abfrage des Schlüsselbunds, notiere sie.
- **Gesehen:** PC ☐  Mac ☐  ______________________________

### 19. Mac: Schlüsselbund gesperrt

- **Tun:** Weile am Mac ganz beenden. Im Terminal `security lock-keychain` eingeben, dann „Weile Test“
  öffnen. Fragt macOS nach dem Kennwort, zuerst **abbrechen**. Danach unter „Sync“ „Erneut versuchen“ und
  diesmal das Kennwort eingeben.
- **Zu sehen:** Weile startet auch ohne Kennwort normal, Notizen gehen auf. „Sync läuft nicht: kein
  Zugriff auf den Schlüsselbund“. Nach dem zweiten Versuch läuft Sync weiter, ohne neuen Code. Dasselbe
  gilt, wenn der Schlüsselbund beim Autostart gesperrt ist.
- **Gesehen:** ☐  ______________________________
- Unter Windows gibt es dazu nichts zu tun: Der Speicher dort ist mit der Anmeldung offen.

### 20. Pause

- **Tun:** Am PC „Pausieren“ ankreuzen, auf beiden etwas schreiben, nach einer Minute die Pause beenden.
- **Zu sehen:** In der Pause kommt nichts an, am Mac steht „nicht erreichbar“. Danach kommt alles nach,
  ohne Code.
- **Dasselbe mit einer Löschung:** In der nächsten Pause am PC eine Notiz in den Papierkorb legen und dort
  „Endgültig löschen …“, am Mac dieselbe Notiz ergänzen, Pause beenden. Auf beiden steht dann „Eine Notiz
  wurde auf einem Gerät endgültig gelöscht und auf dem anderen weiter bearbeitet. …“, darüber weiter
  „Abgeglichen“; die Prüfung aus Schritt 13 sagt „Alles gleich“. Die Notiz gibt es nur noch am Mac.
- **Gesehen:** ☐  Löschung: ☐  ______________________________

### 21. Aussehen und Sprache

- **Tun:** Die Ansicht „Sync“ und den Dialog „Mit einem Gerät verbinden …“ (bis vor „Weiter“) auf beiden
  Rechnern ansehen: hell, dunkel, Deutsch, Englisch, und einmal in einem schmalen Fenster.
- **Zu sehen:** Alles ist lesbar, nichts abgeschnitten, das Zeichen in der Kopfzeile bricht nicht um.
- **Gesehen:** PC ☐  Mac ☐  ______________________________

---

## Teil E: Bibliothek wechseln und zurückholen

### ★ 22. Sicherung zurückspielen und wieder verbinden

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
- **Gesehen:** Warnung ☐  Notiz zurück ☐  alter Eintrag entfernt ☐

### 23. Zu einer anderen Bibliothek und zurück

- **Tun:** Am Mac unter „Speicherort“ „Bibliothek aus Sicherung anlegen …“, die neue in einen leeren Ordner.
  Ansehen. Dann „Andere Bibliothek öffnen …“ und die bisherige wählen.
- **Zu sehen:** In der neuen ist Sync aus, und der PC zeigt den Mac als nicht erreichbar. Zurück in der
  bisherigen verbinden sich beide von selbst wieder, ohne Code.
- **Und die Sperre:** Weile fragt nach, wenn eine Bibliothek auf einem anderen Rechner offen ist. Lege
  dafür, solange die neue offen ist, im Ordner der bisherigen eine Textdatei `weile.lock` mit dem Inhalt
  `{"host":"anderer-rechner","pid":1,"since":0}` an und öffne sie dann wie oben. Weile nennt den
  „anderen Rechner“; nach „Trotzdem öffnen“ verbinden sich beide ebenso von selbst.
- **Gesehen:** ☐  mit Rückfrage ☐  ______________________________

### 24. Bibliothek verschieben

- **Tun:** Am Mac „Speicherort → Verschieben …“ in einen anderen Ordner.
- **Zu sehen:** Sync läuft danach weiter, ohne Code.
- **Gesehen:** ☐  ______________________________

---

## Teil F: Trennen

### ★ 25. Gerät entfernen und mit neuem Schlüssel zurück

- **Tun:** Am PC beim Mac „Entfernen …“ → „Ja, entfernen“. Den Mac ansehen. Dann am PC „Gerät
  hinzufügen“ und am Mac „Wieder verbinden …“ (oder „Mit einem Gerät verbinden …“).
- **Zu sehen:** Der Mac behält alle Notizen und sagt, dass er am PC nicht mehr eingetragen ist oder aus dem
  Verbund entfernt wurde. Nach dem neuen Code sind beide wieder verbunden; ersetzt wird nichts.
- **Gesehen:** ☐  ______________________________

### 26. Neuer Schlüssel von Hand

- **Tun:** Am Mac „Sync → Erweitert → Neuen Schlüssel erzeugen …“ und bestätigen. Eine Minute warten. Dann
  am PC „Gerät hinzufügen“, am Mac „Mit einem Gerät verbinden …“ → PC → „Wieder verbinden“, Code auf
  beiden bestätigen. Am PC den alten, nicht verbundenen Eintrag des Macs „Entfernen …“.
- **Zu sehen:** Bis zum neuen Code kommt der Mac nicht mehr an den PC; dort steht „nicht erreichbar“ mit
  dem Hinweis auf einen neuen Schlüssel. Ersetzt wird nichts. Danach steht der Mac am PC zweimal, bis du
  den alten Eintrag entfernst.
- **Gesehen:** ☐  ______________________________

### 27. Verlassen, wenn der andere da ist

- **Tun:** Beide Geräte sind verbunden. Am Mac „Verbund verlassen …“ → „Ja, verlassen“.
- **Zu sehen:** Sync ist am Mac aus, die Notizen bleiben. Am PC verschwindet der Mac nach wenigen Sekunden
  von selbst.
- **Gesehen:** ☐  ______________________________

### 28. Verlassen, wenn der andere aus ist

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
4. Nach einer Prüfung mit Abweichungen: **„Diagnose speichern …“**. Die Datei `weile-sync-<Zahl>.json`
   liegt im Zielordner für Exporte (sonst „Downloads“). Sie enthält Kennungen, Prüfwerte und Zahlen,
   keinen Text, keine Titel und keine Schlüssel.
5. Falls es um gekoppelte oder doppelte Geräte geht: `device.json` aus dem Ordner von „Weile Test“ (siehe
   „Frisch anfangen“). Darin stehen nur Kennungen und Zähler.
6. Stürzt Weile ab: am Mac der Bericht aus „Konsole → Absturzberichte“, unter Windows der Eintrag aus
   „Ereignisanzeige → Windows-Protokolle → Anwendung“. Beide stammen vom System und können Pfade mit
   deinem Benutzernamen enthalten; sieh sie vorher durch.

**Nie schicken:** `weile.db` (auch nicht `-wal`), den Ordner `backups` mit den Sicherungen,
`attachments` und Exporte. Dort stehen deine Notizen, in der Datenbank auch das Token für KI-Agenten. Der
private Sync-Schlüssel steht in keiner Datei von Weile, nur im Schlüsselbund.

## Danach aufräumen

Auf beiden „Weile Test“ beenden und deinstallieren. Den Ordner `io.weile.desktop.test` (wieder: mit
`.test` am Ende) und die gewählten Testordner löschen. Einträge im Schlüsselbund heißen
`io.weile.desktop.test.sync` und können weg.
