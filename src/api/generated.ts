// Erzeugt aus den Rust-Typen (src-tauri/src/bindings.rs). Nicht von Hand ändern, sondern neu
// erzeugen: WEILE_UPDATE_BINDINGS=1 cargo test -p weile-app bindings

/**
 * Ergebnis von [`crate::Store::add_attachment`].
 */
export type AddedAttachment = { attachment: Attachment, 
/**
 * `attachment:<hash>`, für die `url` des Blocks.
 */
url: string, 
/**
 * Aufnahmezeit aus EXIF, z. B. `2024-07-14T18:22:05` (Ortszeit der Kamera) oder mit
 * Versatz `2024-07-14T18:22:05+02:00`, falls die Kamera ihn mitschreibt.
 */
takenAt: string | null, };

/**
 * Marken von vor einer Übernahme, nur von dem, was dabei anders wurde. Je Block `None`: Es gab ihn hier nicht.
 */
export type AdoptedOver = { 
/**
 * Titel und Metadaten bzw. die Person.
 */
meta?: string, structure?: string, blocks: { [key in string]: string | null }, };

export type AgentLogEntry = { id: number, at: number, tool: string, 
/**
 * Angaben des Aufrufs (JSON, gekürzt).
 */
args: string, ok: boolean, refs: Array<AgentLogRef>, };

/**
 * Was ein Eintrag an den Agenten gegeben hat, für die Anzeige aufgelöst.
 */
export type AgentLogRef = { id: string, 
/**
 * `note`, `topic` oder `person` (`documents.kind` hat eine CHECK-Bedingung).
 */
kind: 'note' | 'topic' | 'person', 
/**
 * Titel bzw. Name, wie er jetzt heißt (leer bei Dokumenten ohne Titel).
 */
label: string, 
/**
 * Ankerzeit (Dokumente), damit Notizen ohne Titel wie überall nach ihrem Zeitpunkt heißen.
 */
anchorAt: number | null, 
/**
 * Liegt im Papierkorb.
 */
deleted: boolean, 
/**
 * Trägt `#privat`/`#private`: Der Agent hat nur die ID gesehen (z. B. in einem Link aus
 * einer anderen Notiz), weder Titel noch Inhalt.
 */
private: boolean, };

export type AgentStatus = { enabled: boolean, running: boolean, allowWrite: boolean, allowPeople: boolean, allowEdit: boolean, peopleDetails: boolean, allowTrash: boolean, allowPeopleEdit: boolean, allowFilesRead: boolean, allowFiles: boolean, 
/**
 * Ordner, aus dem Agenten Dateien per Pfad anhängen dürfen.
 */
importDir: string | null, port: number, 
/**
 * Standardport dieser Umgebung (PROD 47321, TEST 47322, DEV 47323, siehe `env`).
 */
defaultPort: number, url: string | null, token: string | null, claudeDesktop: ClaudeDesktopStatus, error: string | null, };

export type Attachment = { hash: string, name: string, mime: string, size: number, createdAt: number, };

/**
 * Woher eine Datei kommen kann, die hier fehlt. Ob die anderen Geräte sie haben, weiß hier niemand.
 */
export type AttachmentSource = "nowhere" | "loading" | "away";

/**
 * Ist die Datei eines Anhangs hier?
 */
export type AttachmentState = { present: boolean, 
/**
 * Nur wenn sie fehlt; `null`: Kein anderes Gerät ist gekoppelt, oder es gibt hier keinen Abgleich.
 */
source: AttachmentSource | null, 
/**
 * Name des anderen Geräts, wenn es nur eines gibt und es einen hat.
 */
device: string | null, };

export type Attendee = { name: string, 
/**
 * Kleingeschrieben; leer, wenn keine `mailto:`-Adresse angegeben ist.
 */
email: string, };

export type AutostartStatus = { enabled: boolean, 
/**
 * Hinweis für die Oberfläche, z. B. in der Entwicklungsversion.
 */
note: string | null, };

export type BackgroundStatus = { 
/**
 * Schließen versteckt nur das Fenster (Standard: an).
 */
enabled: boolean, 
/**
 * Die einmalige Frage wurde beantwortet oder die Einstellung bewusst gesetzt.
 */
asked: boolean, };

/**
 * Eine vorhandene Sicherung.
 */
export type BackupInfo = { fileName: string, 
/**
 * Zeitpunkt der Sicherung (ms UTC, auf die Sekunde genau).
 */
createdAt: number, size: number, reason: BackupReason, };

/**
 * Anlass einer Sicherung; steht im Dateinamen.
 */
export type BackupReason = "daily" | "beforeMigration" | "beforeRestore" | "manual" | "beforeMove" | "beforeSync";

export type BackupStatus = { dir: string, isDefault: boolean, 
/**
 * Neueste zuerst.
 */
backups: Array<BackupInfo>, warnings: Array<string>, 
/**
 * Zweiter Sicherungsort; `None`, wenn keiner eingerichtet ist.
 */
second: SecondStatus | null, };

/**
 * Ein Block im BlockNote-Format (`editor.document`).
 *
 * `props` und `content` werden nicht weiter typisiert: Der Kern speichert sie verlustfrei
 * und liest nur gezielt Text, Links (`docLink`) und Tags (`tag`) heraus.
 */
export type BlockJson = { id: string, type: string, props: Record<string, unknown>, content?: unknown, children: Array<BlockJson>, };

/**
 * Eine Fassung eines einzelnen Blocks (Historie pro Block). Bearbeitungen innerhalb des
 * Zusammenfassungsfensters bilden eine Fassung von `at` bis `until`.
 */
export type BlockVersion = { versionId: number, at: number, until: number, 
/**
 * Block wurde hier entfernt; dann ist `block` leer.
 */
deleted: boolean, 
/**
 * Der Block ohne Kinder (die haben ihre eigene Historie).
 */
block: BlockJson | null, 
/**
 * Diese Fassung hat ein KI-Agent geschrieben.
 */
byAgent: boolean, };

/**
 * Ein Kalender-Abo.
 */
export type Calendar = { id: string, name: string, url: string, createdAt: number, 
/**
 * Letzter erfolgreicher Abruf.
 */
fetchedAt: number | null, 
/**
 * Fehler des letzten Abrufs; leer, wenn er geklappt hat.
 */
error: string, 
/**
 * Hinweise des letzten erfolgreichen Abrufs (z. B. unbekannte Zeitzonen).
 */
warnings: Array<string>, 
/**
 * Gespeicherte Termine.
 */
events: number, };

/**
 * Ein Termin, wie ihn die Oberfläche bekommt.
 */
export type CalendarEvent = { calendarId: string, calendarName: string, uid: string, instance: number, startAt: number, endAt: number, allDay: boolean, tz: string, summary: string, location: string, description: string, attendees: Array<Attendee>, 
/**
 * Notiz zu diesem Termin (nicht im Papierkorb), falls schon angelegt.
 */
noteId: string | null, };

/**
 * Was die Einstellungen über Claude Desktop zeigen.
 */
export type ClaudeDesktopStatus = { 
/**
 * Name des Eintrags; je Umgebung ein anderer, damit TEST nicht den von PROD ersetzt.
 */
name: string, 
/**
 * Programm, das Claude Desktop startet (mit `--mcp-stdio`). `None`: macOS führt die App unter
 * einem wechselnden Pfad aus, weil sie noch nicht verschoben wurde.
 */
program: string | null, 
/**
 * Gibt es Claude Desktop auf diesem Rechner?
 */
found: boolean, 
/**
 * Steht dieses Weile in seiner Konfiguration?
 */
added: boolean, };

/**
 * Eine Fassung, die zur Wahl steht, siehe `weile_core::ConflictSide`.
 */
export type ConflictSide = { 
/**
 * Für `syncResolveConflict`.
 */
uid: string, 
/**
 * `null`: dieses Gerät.
 */
device: string | null, 
/**
 * Letzte Bearbeitung der Fassung.
 */
at: number, 
/**
 * Das steht gerade da.
 */
current: boolean, 
/**
 * Der ganze Block ohne Unterblöcke; `null`: gelöscht (nur bei `conflict.kind` „deleted“) oder kein Block.
 */
block: BlockJson | null, 
/**
 * Titel bzw. Wert des Personenfelds (Listen: ein Eintrag je Zeile, Geburtstag wie gespeichert).
 */
text: string | null, };

/**
 * Ein offener Konflikt.
 */
export type ConflictView = { conflict: SyncConflict, 
/**
 * Titel der Notiz bzw. Name der Person; kann leer sein.
 */
title: string, 
/**
 * Jedes mögliche Ergebnis einmal, das gezeigte zuerst.
 */
sides: Array<ConflictSide>, 
/**
 * Nur neben einer Löschung: weitere Fassungen des Blocks. Löschen träfe auch sie; nach „Behalten“ stehen sie zur
 * Wahl.
 */
more: Array<ConflictSide>, 
/**
 * Worin sie sich unterscheiden: `type`, `content`, `props.<Schlüssel>`, `title` oder der Name des Personenfelds.
 * Leer, wenn eine davon gelöscht ist.
 */
fields: Array<string>, 
/**
 * Fingerabdruck des Gezeigten; ist es bei der Wahl nicht mehr dasselbe, scheitert sie mit `settled`.
 */
seen: string, };

export type DocumentData = { blocks: Array<BlockJson>, id: string, title: string, anchorAt: number, anchorTz: string, snippet: string, tags: Array<string>, createdAt: number, updatedAt: number, deletedAt: number | null, 
/**
 * Anzahl offener Aufgaben im Dokument.
 */
openTasks: number, 
/**
 * Früheste Fälligkeit einer offenen Aufgabe (ms UTC; ganztägig: Tagesbeginn).
 */
nextDueAt: number | null, nextDueAllDay: boolean, 
/**
 * Notiz oder Thema; fehlt in älteren Exporten (dann Notiz).
 */
kind: DocumentKind, 
/**
 * Von einem KI-Agenten angelegt (über MCP).
 */
agentCreated: boolean, 
/**
 * Letzte Änderung durch einen KI-Agenten (ms UTC), falls es eine gab.
 */
agentChangedAt: number | null, };

/**
 * Marken eines Dokuments, wie es angezeigt ist.
 */
export type DocumentHeads = { meta: string, structure: string, 
/**
 * Je Block-ID.
 */
blocks: { [key in string]: string }, };

/**
 * Art eines Dokuments: Notiz (hängt an einer Ankerzeit, steht in der Timeline), Thema
 * (allgemein gültig, z. B. zu einem Projekt; ohne Zeitpunkt, nicht in der Timeline) oder Canvas
 * (Karten und Pfeile auf einer Fläche; mit Ankerzeit in der Timeline wie eine Notiz).
 */
export type DocumentKind = "note" | "topic" | "canvas";

export type DocumentMeta = { id: string, title: string, anchorAt: number, anchorTz: string, snippet: string, tags: Array<string>, createdAt: number, updatedAt: number, deletedAt: number | null, 
/**
 * Anzahl offener Aufgaben im Dokument.
 */
openTasks: number, 
/**
 * Früheste Fälligkeit einer offenen Aufgabe (ms UTC; ganztägig: Tagesbeginn).
 */
nextDueAt: number | null, nextDueAllDay: boolean, 
/**
 * Notiz oder Thema; fehlt in älteren Exporten (dann Notiz).
 */
kind: DocumentKind, 
/**
 * Von einem KI-Agenten angelegt (über MCP).
 */
agentCreated: boolean, 
/**
 * Letzte Änderung durch einen KI-Agenten (ms UTC), falls es eine gab.
 */
agentChangedAt: number | null, };

/**
 * Neue Fälligkeit einer Aufgabe (für `Store::set_task_due`).
 */
export type DueInput = { at: number, allDay: boolean, 
/**
 * IANA-Zone, in der die Fälligkeit gemeint ist.
 */
tz: string, };

/**
 * Ein seit dem Ausgangsstand bearbeiteter oder entfernter Block.
 *
 * `heads` und `before` sind ein Paar: Sie beschreiben denselben Stand und werden nur zusammen ersetzt, aus dem Laden,
 * aus `SaveResult::merged` oder nach `SaveResult::saved`. Eine alte Marke mit neuem `before` beschriebe einen Stand, den
 * es nie gab; dann kann eine Eingabe still verloren gehen.
 */
export type EditedBlock = { id: string, 
/**
 * `None`: Den Block gab es im Ausgangsstand nicht.
 */
heads: string | null, 
/**
 * Was der Editor davor zeigte (`children` zählt nicht); `None`: hier neu angelegt oder wieder eingefügt.
 */
before: BlockJson | null, };

/**
 * Vom Frontend erzeugte Markdown-Datei (die Umwandlung braucht BlockNote).
 */
export type ExportFile = { id: string, 
/**
 * Dateiname ohne Endung, z. B. `2026-12-06_1432_Planung`.
 */
name: string, markdown: string, };

/**
 * Der Anfang einer Seite, bis zum Ende ihres Kopfs.
 */
export type FetchedPage = { 
/**
 * Adresse nach allen Weiterleitungen.
 */
url: string, html: string, };

export type GraphData = { documents: Array<DocumentMeta>, people: Array<GraphPerson>, 
/**
 * Links zwischen Dokumenten: (Quelle, Ziel), jedes Paar einmal.
 */
links: Array<[string, string]>, 
/**
 * (Dokument, Tag), jedes Paar einmal.
 */
tags: Array<[string, string]>, 
/**
 * (Dokument, Person), jedes Paar einmal.
 */
mentions: Array<[string, string]>, };

export type GraphPerson = { id: string, displayName: string, };

/**
 * Ein Zeitpunkt, zu dem sich ein Dokument geändert hat (für den Historien-Regler).
 */
export type HistoryPoint = { at: number, };

/**
 * Ergebnis eines Imports (z. B. aus vCard).
 */
export type ImportResult = { created: Array<Person>, 
/**
 * Übersprungen, weil schon vorhanden: Anzeigename und Grund.
 */
skipped: Array<ImportSkip>, };

export type ImportSkip = { name: string, reason: string, };

/**
 * Ein Wert mit Bezeichnung, z. B. `{label: "Arbeit", value: "anna@firma.de"}`.
 */
export type LabeledValue = { label: string, value: string, };

/**
 * Antwort auf „Andere Bibliothek öffnen“: geöffnet oder Rückfrage wegen fremder Sperre.
 */
export type LibraryOpenResult = { "kind": "opened", status: LibraryStatus, } | { "kind": "locked", dir: string, host: string, since: string, } | { "kind": "cancelled" };

export type LibraryStatus = { dir: string, isDefault: boolean, 
/**
 * Name des Sync-Dienstes, wenn der Ordner in einem liegt (Warnung).
 */
syncService: string | null, 
/**
 * Alter Ordner nach einem Umzug (zum Löschen angeboten).
 */
previous: string | null, 
/**
 * Liegt im Standardordner eine Bibliothek (zum Zurückwechseln)?
 */
defaultHasLibrary: boolean, host: string, };

/**
 * Neue Angaben für einen gespeicherten Link; was fehlt, bleibt, wie es ist.
 */
export type LinkEdit = { title?: string, description?: string, tags?: Array<string>, };

/**
 * Ein Dokument mit den Marken zu genau diesem Stand.
 */
export type LoadedDocument = { heads: DocumentHeads, blocks: Array<BlockJson>, id: string, title: string, anchorAt: number, anchorTz: string, snippet: string, tags: Array<string>, createdAt: number, updatedAt: number, deletedAt: number | null, 
/**
 * Anzahl offener Aufgaben im Dokument.
 */
openTasks: number, 
/**
 * Früheste Fälligkeit einer offenen Aufgabe (ms UTC; ganztägig: Tagesbeginn).
 */
nextDueAt: number | null, nextDueAllDay: boolean, 
/**
 * Notiz oder Thema; fehlt in älteren Exporten (dann Notiz).
 */
kind: DocumentKind, 
/**
 * Von einem KI-Agenten angelegt (über MCP).
 */
agentCreated: boolean, 
/**
 * Letzte Änderung durch einen KI-Agenten (ms UTC), falls es eine gab.
 */
agentChangedAt: number | null, };

/**
 * Eine Person mit der Marke zu genau diesem Stand. Die Angaben und `heads` sind das nächste Paar für `PersonBase`:
 * beide übernehmen oder beide alten behalten, auch wenn beim Speichern nichts zu schreiben war.
 */
export type LoadedPerson = { heads: string, id: string, displayName: string, createdAt: number, updatedAt: number, deletedAt: number | null, 
/**
 * Von einem KI-Agenten angelegt (über MCP).
 */
agentCreated: boolean, 
/**
 * Anrede bzw. akademischer Titel, z. B. „Dr.“.
 */
prefix: string, firstName: string, lastName: string, nickname: string, company: string, department: string, 
/**
 * Position/Funktion.
 */
jobTitle: string, emails: Array<LabeledValue>, phones: Array<LabeledValue>, addresses: Array<PostalAddress>, urls: Array<LabeledValue>, 
/**
 * `""`, `"JJJJ-MM-TT"` oder `"--MM-TT"` (Jahr unbekannt, wie in vCard 4).
 */
birthday: string, note: string, };

export type MailConfig = { 
/**
 * Wird abgerufen? Aus, solange nichts eingerichtet ist.
 */
enabled: boolean, 
/**
 * IMAP-Server, z. B. `imap.example.org` (ohne Schema und Port).
 */
host: string, port: number, username: string, 
/**
 * Nur Mails von diesen Adressen werden Notizen (Kleinbuchstaben, ohne Dubletten).
 */
allowedSenders: Array<string>, };

/**
 * Was die Einstellungen anzeigen.
 */
export type MailInboxInfo = { config: MailConfig, status: MailStatus, 
/**
 * Liegt für dieses Konto ein Passwort im Schlüsselbund?
 */
hasPassword: boolean, 
/**
 * Fehler beim Zugriff auf den Schlüsselbund, falls einer auftrat.
 */
keyringError: string | null, 
/**
 * Bisher importierte Mails (alle Abrufe).
 */
importedTotal: number, importedFolder: string, rejectedFolder: string, 
/**
 * Gekoppelte Geräte, die auch Mails abholen.
 */
others: Array<MailOtherInbox>, 
/**
 * Nur nach dem Speichern oder Entfernen: Das hat geklappt, aber das Passwort des bisherigen Kontos ließ sich
 * nicht löschen, aus diesem Grund.
 */
oldPasswordError?: string, };

/**
 * Ein anderes Gerät, das Mails abholt.
 */
export type MailOtherInbox = { 
/**
 * Für `turnOff` beim Speichern.
 */
deviceId: string, name: string, };

export type MailRejected = { 
/**
 * Absender laut `From` (kann gefälscht sein).
 */
sender: string, reason: string, };

/**
 * Ergebnis des letzten Abrufs, für die Einstellungen.
 */
export type MailStatus = { 
/**
 * Letzter Abruf (ms UTC), ob erfolgreich oder nicht.
 */
checkedAt: number | null, 
/**
 * Fehler des letzten Abrufs; leer, wenn er geklappt hat.
 */
error: string, 
/**
 * Beim letzten Abruf angelegte Notizen.
 */
lastImported: number, 
/**
 * Beim letzten Abruf nicht importierte Mails (Absender und Grund), höchstens [`MAX_REJECTED`].
 */
lastRejected: Array<MailRejected>, };

/**
 * Eine in einem Dokument erwähnte Person.
 */
export type MentionedPerson = { person: Person, 
/**
 * Stand zur Ankerzeit des Dokuments, falls die Person damals schon erfasst war.
 */
then: PersonData | null, };

/**
 * Der Stand nach einer Speicherung, wenn er vom Gesendeten abweicht.
 *
 * `title` und `heads.meta` sind ein Paar wie Block und Marke: beide übernehmen oder, solange hier am Titel geschrieben
 * wird, den alten Titel mit seiner alten Marke behalten.
 */
export type MergedDocument = { title: string, blocks: Array<BlockJson>, heads: DocumentHeads, };

export type NearDocument = { 
/**
 * Abstand der Ankerzeit zum Bezugsdokument in ms (negativ = früher).
 */
deltaMs: number, sharedTags: Array<string>, 
/**
 * Anzeigenamen der Personen, die in beiden Dokumenten erwähnt sind.
 */
sharedPeople: Array<string>, id: string, title: string, anchorAt: number, anchorTz: string, snippet: string, tags: Array<string>, createdAt: number, updatedAt: number, deletedAt: number | null, 
/**
 * Anzahl offener Aufgaben im Dokument.
 */
openTasks: number, 
/**
 * Früheste Fälligkeit einer offenen Aufgabe (ms UTC; ganztägig: Tagesbeginn).
 */
nextDueAt: number | null, nextDueAllDay: boolean, 
/**
 * Notiz oder Thema; fehlt in älteren Exporten (dann Notiz).
 */
kind: DocumentKind, 
/**
 * Von einem KI-Agenten angelegt (über MCP).
 */
agentCreated: boolean, 
/**
 * Letzte Änderung durch einen KI-Agenten (ms UTC), falls es eine gab.
 */
agentChangedAt: number | null, };

export type ParallelDocument = { 
/**
 * Zeitraum, in dem das andere Dokument parallel bearbeitet wurde.
 */
from: number, to: number, id: string, title: string, anchorAt: number, anchorTz: string, snippet: string, tags: Array<string>, createdAt: number, updatedAt: number, deletedAt: number | null, 
/**
 * Anzahl offener Aufgaben im Dokument.
 */
openTasks: number, 
/**
 * Früheste Fälligkeit einer offenen Aufgabe (ms UTC; ganztägig: Tagesbeginn).
 */
nextDueAt: number | null, nextDueAllDay: boolean, 
/**
 * Notiz oder Thema; fehlt in älteren Exporten (dann Notiz).
 */
kind: DocumentKind, 
/**
 * Von einem KI-Agenten angelegt (über MCP).
 */
agentCreated: boolean, 
/**
 * Letzte Änderung durch einen KI-Agenten (ms UTC), falls es eine gab.
 */
agentChangedAt: number | null, };

export type Person = { id: string, displayName: string, createdAt: number, updatedAt: number, deletedAt: number | null, 
/**
 * Von einem KI-Agenten angelegt (über MCP).
 */
agentCreated: boolean, 
/**
 * Anrede bzw. akademischer Titel, z. B. „Dr.“.
 */
prefix: string, firstName: string, lastName: string, nickname: string, company: string, department: string, 
/**
 * Position/Funktion.
 */
jobTitle: string, emails: Array<LabeledValue>, phones: Array<LabeledValue>, addresses: Array<PostalAddress>, urls: Array<LabeledValue>, 
/**
 * `""`, `"JJJJ-MM-TT"` oder `"--MM-TT"` (Jahr unbekannt, wie in vCard 4).
 */
birthday: string, note: string, };

/**
 * Die Angaben, die ein Formular zeigte, mit der Marke dazu. Beide stammen aus demselben Stand.
 */
export type PersonBase = { before: PersonData, heads: string, };

/**
 * Bearbeitbare Angaben zu einer Person. Alle Felder sind optional (leer).
 */
export type PersonData = { 
/**
 * Anrede bzw. akademischer Titel, z. B. „Dr.“.
 */
prefix: string, firstName: string, lastName: string, nickname: string, company: string, department: string, 
/**
 * Position/Funktion.
 */
jobTitle: string, emails: Array<LabeledValue>, phones: Array<LabeledValue>, addresses: Array<PostalAddress>, urls: Array<LabeledValue>, 
/**
 * `""`, `"JJJJ-MM-TT"` oder `"--MM-TT"` (Jahr unbekannt, wie in vCard 4).
 */
birthday: string, note: string, };

/**
 * Ein Stand aus der Historie einer Person.
 */
export type PersonVersion = { 
/**
 * Beginn der (ggf. zusammengefassten) Bearbeitung.
 */
validFrom: number, lastEdit: number, data: PersonData, deletedAt: number | null, };

export type PostalAddress = { label: string, street: string, postalCode: string, city: string, region: string, country: string, };

/**
 * Eine offene Löschabfrage: Das Ziel wurde endgültig gelöscht, es gibt aber Versionen, die die
 * Löschung nicht kannte.
 */
export type PurgeQuestion = { target: SyncObject, 
/**
 * Titel (Dokument) bzw. Anzeigename (Person) der neuesten Version.
 */
title: string, 
/**
 * Die Löschung, auf die eine Antwort sich bezieht.
 */
deletionUid: string, 
/**
 * Gerät, das gelöscht hat.
 */
deletedBy: string, 
/**
 * Geräte der Bearbeitungen, die die Löschung nicht kannte (sortiert).
 */
editedBy: Array<string>, 
/**
 * Das Ziel ist auf diesem Gerät sichtbar.
 */
presentHere: boolean, };

/**
 * Eine offene Löschfrage.
 */
export type PurgeQuestionView = { question: PurgeQuestion, 
/**
 * Name zu `question.deletedBy`; `null`: dieses Gerät.
 */
deletedBy: string | null, 
/**
 * Namen zu `question.editedBy`, jeder einmal, dieses Gerät (`null`) zuerst. Kann auch das löschende nennen.
 */
editedBy: Array<string | null>, 
/**
 * Wann gelöscht wurde, nach der Uhr dort.
 */
deletedAt: number, 
/**
 * Wie `ConflictView.seen`.
 */
seen: string, };

/**
 * Die Frage vor dem Beenden.
 */
export type QuitQuestion = { round: number, 
/**
 * Zählt, wie oft gefragt wurde; das Fenster bestätigt damit, dass die Frage zu sehen ist.
 */
ask: number, 
/**
 * Kennung des Fensters, das fragt.
 */
asker: string, 
/**
 * Leer: Inzwischen ist alles gespeichert.
 */
windows: Array<QuitWindow>, };

/**
 * Ein Fenster, in dem etwas offen ist.
 */
export type QuitWindow = { main: boolean, 
/**
 * Name eines Notizfensters; leer, wenn er nicht zu haben war.
 */
title: string, 
/**
 * `false`: Es hat nicht geantwortet, also ist unbekannt, ob dort noch etwas steht.
 */
answered: boolean, texts: Array<UnsavedText>, 
/**
 * Das Speichern wird weiter versucht. Text einer endgültig gelöschten Notiz ist nur noch zu kopieren.
 */
retrying: boolean, };

export type ReminderSettings = { enabled: boolean, 
/**
 * Uhrzeit für ganztägige Fälligkeiten, `HH:MM`.
 */
allDayTime: string, };

/**
 * Eine Fassung, die eine andere ersetzt hat und die niemand mehr ansieht, wo es keine Wahl gibt.
 */
export type ReplacedVersion = { 
/**
 * Block-ID oder `title`.
 */
target: string, uid: string, 
/**
 * Der ersetzte Titel. Anders als ein Block hat er keine Historie.
 */
title: string | null, };

/**
 * Der Stand, von dem eine Speicherung ausging. Jede Marke gehört zu dem Inhalt, der mit ihr geladen oder gespeichert
 * wurde (siehe `EditedBlock`); das gilt auch für `structure` und die Reihenfolge, von der der Editor ausging.
 */
export type SaveBase = { meta: string, edited: Array<EditedBlock>, removed: Array<EditedBlock>, 
/**
 * `None`: Reihenfolge und Einrückung hier nicht geändert.
 */
structure: string | null, };

/**
 * Die Felder ab `saved` füllt nur eine Speicherung mit Ausgangsstand.
 */
export type SaveResult = { created: Array<string>, updated: Array<string>, deleted: Array<string>, structureChanged: boolean, 
/**
 * Die Marken für die nächste Bearbeitung, falls der Editor bei seinem Inhalt bleibt. Jede bildet mit dem Gesendeten
 * das neue Paar `heads`/`before`: `before` ist, was gesendet wurde (bei einem gelöschten Block nichts), nicht, was
 * inzwischen im Editor steht. Genannt ist jeder geschriebene (auch gelöschte) Block und jeder bearbeitete, für den
 * nichts zu schreiben war, wenn die Marke in `SaveBase` schon die jetzige war.
 *
 * Stand die Eingabe durch eine Fassung da, die der Editor nicht kennt, fehlt der Block hier: Mit deren Marke gölte
 * ein hier ebenfalls gesetzter Haken nicht mehr als Eingabe und ginge mit, wenn das andere Gerät seinen zurücknimmt.
 * Der Editor behält dann Marke **und** `before` und schickt seine Änderung wieder mit. Fehlt ein gelöschter Block,
 * gab es ihn schon nicht mehr: Er behält die Marke, `before` wird `None`; wieder eingefügt ist er eine neue Eingabe.
 */
saved?: { [key in string]: string }, 
/**
 * Dasselbe für die Reihenfolge, falls sie geschrieben wurde. Fehlt sie, behält der Editor die alte Marke **und** die
 * alte Reihenfolge.
 */
savedStructure?: string, 
/**
 * Der neue Stand mit seinen Marken, falls er vom Gesendeten abweicht. Blöcke und Marken nur zusammen übernehmen.
 */
merged?: MergedDocument, };

/**
 * Ein gespeicherter Link: ein `bookmark`-Block in einem Dokument.
 */
export type SavedLink = { documentId: string, blockId: string, url: string, 
/**
 * Leer, solange keiner abgerufen oder eingetragen ist.
 */
title: string, description: string, 
/**
 * Eigene Tags des Links (nicht die übrigen des Dokuments).
 */
tags: Array<string>, 
/**
 * Seit wann der Block ein Link ist (ms UTC).
 */
savedAt: number, 
/**
 * Das Dokument, in dem der Link steht.
 */
document: DocumentMeta, };

/**
 * Der Stand nach `set_title`. `title` und `heads` sind das nächste Paar für `TitleBase`: beide übernehmen oder beide
 * alten behalten, auch wenn nichts zu schreiben war.
 */
export type SavedTitle = { heads: string, id: string, title: string, anchorAt: number, anchorTz: string, snippet: string, tags: Array<string>, createdAt: number, updatedAt: number, deletedAt: number | null, 
/**
 * Anzahl offener Aufgaben im Dokument.
 */
openTasks: number, 
/**
 * Früheste Fälligkeit einer offenen Aufgabe (ms UTC; ganztägig: Tagesbeginn).
 */
nextDueAt: number | null, nextDueAllDay: boolean, 
/**
 * Notiz oder Thema; fehlt in älteren Exporten (dann Notiz).
 */
kind: DocumentKind, 
/**
 * Von einem KI-Agenten angelegt (über MCP).
 */
agentCreated: boolean, 
/**
 * Letzte Änderung durch einen KI-Agenten (ms UTC), falls es eine gab.
 */
agentChangedAt: number | null, };

export type SearchHit = { 
/**
 * Textausschnitt mit Treffer; Treffer sind mit `[` `]` markiert.
 */
excerpt: string, id: string, title: string, anchorAt: number, anchorTz: string, snippet: string, tags: Array<string>, createdAt: number, updatedAt: number, deletedAt: number | null, 
/**
 * Anzahl offener Aufgaben im Dokument.
 */
openTasks: number, 
/**
 * Früheste Fälligkeit einer offenen Aufgabe (ms UTC; ganztägig: Tagesbeginn).
 */
nextDueAt: number | null, nextDueAllDay: boolean, 
/**
 * Notiz oder Thema; fehlt in älteren Exporten (dann Notiz).
 */
kind: DocumentKind, 
/**
 * Von einem KI-Agenten angelegt (über MCP).
 */
agentCreated: boolean, 
/**
 * Letzte Änderung durch einen KI-Agenten (ms UTC), falls es eine gab.
 */
agentChangedAt: number | null, };

/**
 * Zustand des zweiten Sicherungsorts für die Oberfläche.
 */
export type SecondStatus = { dir: string, 
/**
 * Erkannter Sync-Dienst (nur ein Hinweis aus dem Pfad).
 */
service: string | null, 
/**
 * Zeitpunkt der neuesten eigenen Sicherung dort (ms UTC).
 */
newestAt: number | null, 
/**
 * Keine eigene Sicherung dort, die jünger als [`STALE_MS`] ist.
 */
stale: boolean, 
/**
 * Ordner nicht erreichbar o. Ä.
 */
error: string | null, };

/**
 * Geteilte Einstellungen, die die Oberfläche direkt liest (`weile_core::sync::settings`). Geändert
 * werden sie einzeln: Eine Ansicht mit altem Stand überschriebe sonst, was inzwischen vom anderen
 * Gerät kam.
 */
export type SharedSettings = { 
/**
 * Zeitfenster der Seitenleiste; `null`: nie gewählt.
 */
contextWindowHours: number | null, 
/**
 * Eigene E-Mail-Adressen, klein geschrieben und sortiert.
 */
myEmails: Array<string>, 
/**
 * Ausgeblendete Namensvorschläge: Dokument → Personen.
 */
unlinkedHidden: { [key in string]: Array<string> }, };

/**
 * Ergebnis einer Prüfung, siehe [`CheckReport`].
 */
export type SyncCheckReport = { 
/**
 * Laufende Nummer seit dem Start der App: Die größere ist das neuere Ergebnis.
 */
number: number, 
/**
 * Beide Geräte haben (nach der Reparatur) denselben Stand.
 */
equal: boolean, documents: number, people: number, attachments: number, repaired: number, 
/**
 * So viele Einträge weichen weiter ab.
 */
differing: number, 
/**
 * Bis zu [`MAX_TITLES`] davon, die Notizen oder Themen sind: Titel, sonst Anfang des Textes. Leer,
 * wenn das andere Gerät geprüft hat: Es nennt nur die Zahl.
 */
titles: Array<string>, checkedAt: number, 
/**
 * Warum erneutes Abgleichen nicht hilft und was stattdessen zu tun ist (ein Gerät benutzt eine
 * ältere Kopie seiner Bibliothek); fertiger Text.
 */
advice: string | null, };

/**
 * Ein offener Konflikt, wie er in `sync_conflicts` steht.
 */
export type SyncConflict = { 
/**
 * `block`, `document` oder `person`.
 */
objectKind: string, 
/**
 * Dokument-ID.
 */
objectId: string, 
/**
 * Block-ID oder Feldname (`title`; bei Personen der Name des Datenfelds).
 */
target: string, 
/**
 * `edit` oder `deleted`.
 */
kind: string, winnerUid: string, otherUids: Array<string>, };

/**
 * Weg, auf dem sich dieses Gerät mit einem anderen verbindet.
 */
export type SyncConnectMode = "join" | "reconnect";

/**
 * Ergebnis des Verbindens.
 */
export type SyncConnected = { 
/**
 * Die Bibliothek wurde ersetzt; die Oberfläche lädt neu.
 */
joined: boolean, 
/**
 * Nach einem Beitritt: Namen der Geräte, mit denen die bisherige Bibliothek gekoppelt war. Dort
 * steht dieses Gerät noch unter seiner alten Kennung und ist von Hand zu entfernen.
 */
formerPeers: Array<string>, 
/**
 * Die Bibliothek ist ersetzt, aber danach ging etwas schief. Weile zeigt es auch als Meldung nach
 * dem Neuladen.
 */
warning: SyncFailure | null, };

/**
 * Was die Oberfläche bekommt, wenn ein Sync-Befehl scheitert.
 */
export type SyncFailure = { kind: SyncFailureKind, 
/**
 * Fertiger Text für den Nutzer.
 */
message: string, 
/**
 * Name des Geräts, auf dem dieses noch in der Liste steht und von Hand zu entfernen ist.
 */
stillPaired: string | null, 
/**
 * Kennung des gekoppelten Geräts, das abgewiesen hat, falls sein Schlüssel es verriet.
 */
peer: string | null, };

/**
 * Art eines [`SyncFailure`].
 */
export type SyncFailureKind = "not_available" | "busy" | "cancelled" | "too_late" | "interrupted" | "bad_address" | "not_found" | "unreachable" | "other_library" | "pairing_closed" | "peer_busy" | "declined" | "pairing_timed_out" | "removed" | "peer_removed" | "key_conflict" | "not_paired" | "version_mismatch" | "behind_own_history" | "damaged" | "still_editing" | "not_running" | "not_connected" | "no_report" | "keychain_unavailable" | "key_missing" | "key_unusable" | "port_in_use" | "no_device_id" | "no_library_id" | "backup_unavailable" | "more_notes" | "library_replaced" | "library_unavailable" | "settled" | "other";

/**
 * Ein Gerät im Netz.
 */
export type SyncFound = { deviceId: string, name: string, 
/**
 * Es hat (nach eigenen Angaben) dieselbe Bibliothek.
 */
sameLibrary: boolean, paired: boolean, };

/**
 * Stand eines Beitritts, siehe [`JoinPhase`].
 */
export type SyncJoinProgress = { "phase": "waiting_for_code" } | { "phase": "snapshot", done: number, total: number, } | { "phase": "replacing" } | { "phase": "attachments", left: number, done: number, total: number, };

/**
 * Etwas, das der Nutzer erfahren soll; kommt einmal.
 */
export type SyncNotice = { kind: SyncNoticeKind, 
/**
 * `null` nur bei `mailTurnedOff`.
 */
object: SyncObject | null, 
/**
 * Kann leer sein.
 */
title: string, 
/**
 * Wer es bearbeitet (`restoredFromTrash`), endgültig gelöscht (`question`) bzw. den Mail-Eingang hier
 * ausgeschaltet hat (`mailTurnedOff`); `null`: dieses Gerät.
 */
device: string | null, };

export type SyncNoticeKind = "restoredFromTrash" | "question" | "mailTurnedOff";

/**
 * Ziel einer Änderung, über das der Bericht Auskunft gibt.
 */
export type SyncObject = { "kind": "document", "id": string } | { "kind": "person", "id": string };

/**
 * Eine Kopplung, deren Code der Nutzer vergleicht.
 */
export type SyncPairing = { code: string, name: string, 
/**
 * Hier bestätigt; es fehlt nur noch die Antwort auf dem anderen Gerät.
 */
confirmed: boolean, 
/**
 * Das andere Gerät verbindet sich mit diesem, nicht umgekehrt.
 */
incoming: boolean, 
/**
 * Beitritt: Die Bibliothek des verbindenden Geräts wird ersetzt. Sonst wird zusammengeführt.
 */
joining: boolean, };

/**
 * Ausgang einer Kopplung, die ein anderes Gerät begonnen hat.
 */
export type SyncPairingEnd = { name: string, result: SyncPairingResult, };

export type SyncPairingResult = "paired" | "declined" | "cancelled" | "timed_out";

/**
 * Wie [`PeerProblem`], mit Typ für die Oberfläche.
 */
export type SyncPeerProblem = "unreachable" | "refused_there" | "device_id_changed" | "paused" | "behind_own_history" | "other";

/**
 * Eine gekoppelte Gegenstelle, siehe [`PeerStatus`].
 */
export type SyncPeerView = { deviceId: string, name: string, connected: boolean, 
/**
 * Es holt gerade Anhänge von hier. Der Abgleich selbst kann dabei schon fertig sein.
 */
sendingFiles: boolean, 
/**
 * Dieses Gerät holt gerade Anhänge von dort.
 */
fetchingFiles: boolean, lastSync: number | null, lastSeen: number | null, 
/**
 * Text, wenn die Versionen nicht zusammenpassen.
 */
paused: string | null, 
/**
 * Rohtext für „Einzelheiten“; was los ist, sagt `problem`. Er bleibt nach einem Neustart
 * stehen, `problem` nicht.
 */
lastError: string, problem: SyncPeerProblem | null, clockSkewMs: number | null, openConflicts: number, openQuestions: number, rejectedAttempts: number, 
/**
 * Eine Prüfung von hier aus läuft.
 */
checking: boolean, 
/**
 * Letztes Ergebnis seit dem Start der App, auch von einer automatischen Prüfung.
 */
lastCheck: SyncCheckReport | null, };

/**
 * Warum der Abgleich nicht läuft, damit die Oberfläche den passenden Ausweg anbieten kann.
 */
export type SyncStartProblem = "keychain_unavailable" | "key_missing" | "key_unusable" | "port_in_use" | "no_device_id" | "no_library_id" | "other";

/**
 * Zustand für die Ansicht „Sync“.
 */
export type SyncStatus = { 
/**
 * In dieser Umgebung vorhanden; sonst hat alles Übrige keine Bedeutung.
 */
available: boolean, enabled: boolean, paused: boolean, 
/**
 * Der Knoten lauscht.
 */
running: boolean, port: number, defaultPort: number, 
/**
 * Name, unter dem andere dieses Gerät sehen.
 */
name: string, 
/**
 * Warum der Abgleich nicht läuft, obwohl er soll, oder nicht einzuschalten war.
 */
error: string | null, 
/**
 * Art zu `error`, wird mit ihm gesetzt und gelöscht.
 */
problem: SyncStartProblem | null, 
/**
 * Der Abgleich läuft, aber Geräte finden sich hier nicht von selbst (mDNS geht nicht).
 */
discoveryError: string | null, 
/**
 * Ein anderes Gerät hat dieses aus dem Verbund entfernt. Nur bei laufendem Knoten bekannt.
 */
removedHere: boolean, 
/**
 * Vor der Anmeldung abgewiesene Verbindungen seit dem Start des Knotens.
 */
rejectedAttempts: number, 
/**
 * Bis dahin (ms seit 1970) werden Kopplungen angenommen.
 */
pairingUntil: number | null, 
/**
 * Ein Code ist zu vergleichen, wie im Ereignis `sync-pairing`.
 */
pairing: SyncPairing | null, 
/**
 * Ein Beitritt läuft, wie im Ereignis `sync-join-progress`.
 */
joining: SyncJoinProgress | null, 
/**
 * Beitreten, Wieder verbinden, Verlassen oder ein Wechsel der Bibliothek läuft; alles andere
 * scheitert so lange mit `busy`.
 */
busy: boolean, 
/**
 * Welche Bibliothek offen ist; `None`, wenn das gerade nicht zu erfahren ist (sie ist gesperrt). Ist
 * die Zahl größer als `libraryGeneration()` dieses Fensters, wurde sie ersetzt, seit es geladen hat:
 * neu laden.
 */
generation: number | null, 
/**
 * Adressen dieses Geräts im eigenen Netz (IPv4), die wahrscheinlichste zuerst; leer, solange der
 * Knoten nicht läuft. Bei jedem Lesen neu bestimmt.
 */
addresses: Array<string>, peers: Array<SyncPeerView>, 
/**
 * Geräte, die sich im Netz melden. Ungeprüfte Angaben.
 */
found: Array<SyncFound>, openConflicts: number, openQuestions: number, 
/**
 * Dokumente in dieser Bibliothek (ohne Papierkorb).
 */
documents: number, };

/**
 * Ziel von `Manager::connect_new`.
 */
export type SyncTarget = { "kind": "found", deviceId: string, } | { "kind": "address", text: string, };

/**
 * Eine Aufgabe: ein Checklisten-Block (`checkListItem`) in einem Dokument.
 */
export type Task = { documentId: string, blockId: string, text: string, checked: boolean, 
/**
 * Seit wann abgehakt (ms UTC); `None` bei offenen Aufgaben.
 */
checkedAt: number | null, 
/**
 * Fälligkeit (ms UTC); bei ganztägig der Beginn des lokalen Tags.
 */
dueAt: number | null, dueAllDay: boolean, 
/**
 * Phase auf dem Board, abgeleitet aus Haken und Status-Chip (siehe `blocks::task_status`).
 */
status: TaskStatus, 
/**
 * Das Dokument, in dem die Aufgabe steht.
 */
document: DocumentMeta, };

/**
 * Eine Änderung an einer Aufgabe oder einem gespeicherten Link außerhalb des Editors (Aufgabenliste, Board, Archivieren,
 * Ansicht „Links“).
 * Als Änderung statt als fertiger Block, damit sie sich auf einen anderen Stand des Blocks
 * anwenden lässt, ohne dessen Text zu überschreiben (`src-tauri/src/open_docs.rs`).
 */
export type TaskEdit = { "kind": "status", status: TaskStatus, } | { "kind": "due", due: DueInput | null, } | { "kind": "link", link: LinkEdit, };

/**
 * Phase einer Aufgabe auf dem Board. Gespeichert wird sie nicht, sondern aus Haken und Chip abgeleitet:
 * offen = kein Haken, kein Chip; in Arbeit / wartet = kein Haken + Chip; erledigt = Haken;
 * archiviert = Haken + Chip „archiviert“. Ein Chip, der nicht zum Haken passt (z. B. „in Arbeit“ an
 * einer abgehakten Aufgabe), zählt nicht: der Haken im Editor bleibt maßgeblich.
 */
export type TaskStatus = "open" | "inProgress" | "pending" | "closed" | "archived";

/**
 * Der Titel, den ein Editor zeigte, mit der Marke dazu (`DocumentHeads::meta`). Beide stammen aus demselben Stand.
 */
export type TitleBase = { before: string, heads: string, };

/**
 * Ein Thema in der Themenliste: das Dokument und die Notizen, die darauf verweisen.
 */
export type TopicSummary = { 
/**
 * Anzahl der Notizen (nicht im Papierkorb), die das Thema per `@` verlinken.
 */
mentions: number, 
/**
 * Späteste Ankerzeit dieser Notizen.
 */
lastMentionAt: number | null, id: string, title: string, anchorAt: number, anchorTz: string, snippet: string, tags: Array<string>, createdAt: number, updatedAt: number, deletedAt: number | null, 
/**
 * Anzahl offener Aufgaben im Dokument.
 */
openTasks: number, 
/**
 * Früheste Fälligkeit einer offenen Aufgabe (ms UTC; ganztägig: Tagesbeginn).
 */
nextDueAt: number | null, nextDueAllDay: boolean, 
/**
 * Notiz oder Thema; fehlt in älteren Exporten (dann Notiz).
 */
kind: DocumentKind, 
/**
 * Von einem KI-Agenten angelegt (über MCP).
 */
agentCreated: boolean, 
/**
 * Letzte Änderung durch einen KI-Agenten (ms UTC), falls es eine gab.
 */
agentChangedAt: number | null, };

/**
 * Text, der sich nicht speichern ließ.
 */
export type UnsavedText = { title: string, text: string, };
