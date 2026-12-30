// Typen, die über `invoke` aus Rust kommen, sind aus den Rust-Typen erzeugt (generated.ts, siehe
// src-tauri/src/bindings.rs). Hier stehen nur Typen, die es allein im Frontend gibt, und die
// Schnittstelle WeileApi.
import type { LangChoice } from '../i18n';
export type * from './generated';
import type {
  AddedAttachment,
  AdoptedOver,
  ReplacedVersion,
  AgentLogEntry,
  AgentStatus,
  AttachmentState,
  AutostartStatus,
  BackgroundStatus,
  BackupStatus,
  BlockJson,
  BlockVersion,
  Calendar,
  CalendarEvent,
  ConflictView,
  DocumentKind,
  DocumentMeta,
  DueInput,
  ExportFile,
  FetchedPage,
  GraphData,
  HistoryPoint,
  ImportResult,
  LibraryOpenResult,
  LibraryStatus,
  LinkEdit,
  LoadedDocument,
  LoadedPerson,
  MailConfig,
  MailInboxInfo,
  MentionedPerson,
  NearDocument,
  ParallelDocument,
  Person,
  PersonBase,
  PersonData,
  PersonVersion,
  PurgeQuestionView,
  QuitQuestion,
  UnsavedText,
  ReminderSettings,
  SaveBase,
  SavedLink,
  SavedTitle,
  SaveResult,
  SearchHit,
  SharedSettings,
  SyncCheckReport,
  SyncConnected,
  SyncConnectMode,
  SyncJoinProgress,
  SyncNotice,
  SyncObject,
  SyncPairing,
  SyncPairingEnd,
  SyncStatus,
  SyncTarget,
  Task,
  TaskEdit,
  TaskStatus,
  TitleBase,
  TopicSummary,
} from './generated';

/** Markierung der Treffer in `SearchHit.excerpt` (wie `HIT_START`/`HIT_END` im Rust-Kern). */
export const HIT_START = '\u0002';
export const HIT_END = '\u0003';

export interface ListOptions {
  from?: number;
  to?: number;
  tag?: string;
}

/** Systemweites Kürzel für die Schnellnotiz (nur Desktop). */
export interface QuickNoteStatus {
  /** Tauri-Schreibweise, z. B. `CommandOrControl+Alt+N`. */
  shortcut: string;
  active: boolean;
  error: string | null;
  note: string | null;
}

export type CloseAnswer = 'background' | 'quit' | 'cancel';

/**
 * Was ein Notizfenster im Hauptfenster öffnen möchte. `moved`: Die Notiz wandert aus ihrem eigenen
 * Fenster ins Hauptfenster (das Fenster schließt gleich) – nicht zum Fenster springen.
 */
export interface MainRoute {
  view: 'doc' | 'person';
  id: string;
  moved?: boolean;
}

export type AgentPermission = 'trash' | 'peopleEdit' | 'filesRead' | 'files';

/** Alles, was das Frontend vom Backend braucht. Umsetzungen: Tauri (echt) und In-Memory (Browser/Tests). */
export interface WeileApi {
  createDocument(tz: string, anchorAt?: number): Promise<DocumentMeta>;
  /**
   * Mit `heads`: Marken zu genau diesem Stand. Eine Marke ist undurchsichtig: nur aufheben und zurückgeben.
   *
   * `forEditor`: Der Editor dieses Fensters zeigt danach diesen Stand und geht von seinen Marken aus. Ohne die Angabe
   * trägt eine Speicherung sonst Haken und Fälligkeiten nach, die er damit schon kennt. Wer nur liest, lässt sie weg.
   */
  getDocument(id: string, opts?: { forEditor?: boolean }): Promise<LoadedDocument>;
  /** Ohne Inhalt, für Namen. */
  documentMeta(id: string): Promise<DocumentMeta>;
  /**
   * Ohne `base` gilt der gesendete Stand als Ganzes. Mit `base` wird nur geschrieben, was es als bearbeitet nennt, und
   * was inzwischen dazukam, bleibt: unstrittig steht es im Ergebnis (`merged`), sonst wird es wählbar.
   *
   * Marke und Inhalt sind immer ein Paar (siehe `EditedBlock`) und werden nur zusammen ersetzt: aus `merged`, oder die
   * Marke aus `saved` mit dem gesendeten Block (auch für Blöcke, die `base` nicht nannte). Ein Block, den `saved` nicht
   * nennt, behält beides; ein entfernter behält die Marke und bekommt `before: null`. Das alles macht `lib/editBase`.
   * Bei einem Fehler ist nichts gespeichert.
   */
  saveDocument(id: string, blocks: BlockJson[], base?: SaveBase): Promise<SaveResult>;
  /**
   * Hängt Blöcke ans Ende eines Dokuments, auch wenn es in einem Editor offen ist: Dann meldet
   * `onBlocksAppended` sie dem Editor, und bis eine Speicherung eines Fensters sie enthält, bringt
   * das Backend sie bei jeder Speicherung aus diesem Fenster wieder mit.
   */
  appendBlocks(id: string, blocks: BlockJson[]): Promise<SaveResult>;
  onBlocksAppended(handler: (e: { id: string; blocks: BlockJson[] }) => void): () => void;
  /**
   * Phase oder Fälligkeit wurde außerhalb des Editors geändert (Aufgabenliste, Board, Archivieren),
   * während das Dokument offen war. Der Editor übernimmt sie; bis dahin trägt das Backend sie bei
   * Speicherungen nach (wie bei `appendBlocks`).
   */
  onTaskEdited(handler: (e: { id: string; blockId: string; edit: TaskEdit }) => void): () => void;
  /**
   * `base`: der gezeigte Titel mit seiner Marke, als Paar. Danach gelten `title` **und** `heads` des Ergebnisses als
   * nächstes Paar, auch wenn nichts zu schreiben war.
   */
  setTitle(id: string, title: string, base?: TitleBase): Promise<SavedTitle>;
  setAnchor(id: string, anchorAt: number, tz: string): Promise<DocumentMeta>;
  /** Notizen und Canvas für die Timeline (ohne Themen), neueste Ankerzeit zuerst. */
  listDocuments(opts?: ListOptions): Promise<DocumentMeta[]>;
  /** Legt ein Thema an (Dokument ohne Zeitpunkt, nicht in der Timeline). */
  createTopic(tz: string, title: string): Promise<DocumentMeta>;
  /** Legt ein leeres Canvas an (Karten und Pfeile); es steht mit dem Zeitpunkt von jetzt in der Timeline. */
  createCanvas(tz: string): Promise<DocumentMeta>;
  /** Notiz in Thema umwandeln oder umgekehrt; Ankerzeit und Inhalt bleiben. Ein Canvas lässt sich nicht umwandeln. */
  setKind(id: string, kind: DocumentKind): Promise<DocumentMeta>;
  /** Themen, zuletzt aktive zuerst (bearbeitet oder in einer Notiz verlinkt). */
  listTopics(): Promise<TopicSummary[]>;
  history(id: string): Promise<HistoryPoint[]>;
  documentAt(id: string, at: number): Promise<BlockJson[]>;
  restoreVersion(id: string, at: number): Promise<SaveResult>;
  /** Alle Fassungen eines Blocks, älteste zuerst (Historie pro Block). */
  blockHistory(id: string, blockId: string): Promise<BlockVersion[]>;
  /** Block auf eine Fassung zurücksetzen (Kinder bleiben); neue Fassung, nichts wird überschrieben. */
  restoreBlock(id: string, versionId: number): Promise<SaveResult>;
  near(id: string, windowMs: number): Promise<NearDocument[]>;
  parallel(id: string): Promise<ParallelDocument[]>;
  backlinks(id: string): Promise<DocumentMeta[]>;
  /** Alles für die Graphansicht; nichts aus dem Papierkorb. */
  graph(): Promise<GraphData>;
  search(query: string): Promise<SearchHit[]>;
  suggestDocuments(query: string, around: number, exclude?: string): Promise<DocumentMeta[]>;
  allTags(): Promise<[string, number][]>;
  /**
   * Aufgaben aller Dokumente außerhalb des Papierkorbs: zuerst die offenen (Dokument nach Ankerzeit,
   * neueste zuerst; darin in Dokument-Reihenfolge), mit `includeDone` danach die zuletzt erledigten.
   * Archivierte fehlen (siehe `listArchivedTasks`).
   */
  listTasks(includeDone: boolean): Promise<Task[]>;
  /** Archivierte Aufgaben, zuletzt abgehakte zuerst. */
  listArchivedTasks(): Promise<Task[]>;
  /** Hakt eine Aufgabe ab oder öffnet sie wieder (ein Status-Chip fällt weg); landet wie jede Bearbeitung in der Historie. */
  setTaskChecked(documentId: string, blockId: string, checked: boolean): Promise<SaveResult>;
  /** Setzt die Phase (Haken + Status-Chip im Block); landet in der Historie. */
  setTaskStatus(documentId: string, blockId: string, status: TaskStatus): Promise<SaveResult>;
  /** Archiviert alle erledigten Aufgaben; gibt ihre Anzahl zurück. */
  archiveClosedTasks(): Promise<number>;
  /** Setzt die Fälligkeit (ersetzt ein vorhandenes `due`-Element im Block) oder entfernt sie mit `null`. */
  setTaskDue(documentId: string, blockId: string, due: DueInput | null): Promise<SaveResult>;
  /** Gespeicherte Links aller Dokumente außerhalb des Papierkorbs, neueste zuerst. */
  listLinks(): Promise<SavedLink[]>;
  /** Das Thema, in dem der Reiter „Links“ Neues ablegt; `title`: sein Name, falls es noch keins gibt. */
  linkCollection(tz: string, title: string): Promise<DocumentMeta>;
  /** Ändert nur, was `link` nennt. */
  editLink(documentId: string, blockId: string, link: LinkEdit): Promise<SaveResult>;
  /** Scheitert, solange das Dokument in einem Editor offen ist. */
  deleteLink(documentId: string, blockId: string): Promise<SaveResult>;
  /** Holt den Kopf einer Seite aus dem Netz. Nur, wenn jemand hier eine Adresse einfügt oder „Neu abrufen“ wählt. */
  fetchPage(url: string): Promise<FetchedPage>;
  /** Öffnet eine Webadresse im Browser. */
  openLink(url: string): Promise<void>;
  trash(id: string): Promise<DocumentMeta>;
  restore(id: string): Promise<DocumentMeta>;
  listTrash(): Promise<DocumentMeta[]>;
  purge(id: string): Promise<void>;
  emptyTrash(): Promise<number>;
  /** Einstellung dieses Geräts; geteilte (`sharedSettings`) lehnen beide ab. */
  getSetting<T = unknown>(key: string): Promise<T | null>;
  setSetting(key: string, value: unknown): Promise<void>;
  /** Einstellungen, die auf allen Geräten gleich sind. Geändert werden sie einzeln, nie als ganze Liste. */
  sharedSettings(): Promise<SharedSettings>;
  setContextWindow(hours: number): Promise<void>;
  /** Eigene E-Mail-Adresse ergänzen oder entfernen (Groß-/Kleinschreibung egal). */
  setMyEmail(address: string, mine: boolean): Promise<void>;
  /** Den Vorschlag ausblenden, die Person in diesem Dokument zu verknüpfen. */
  hideUnlinked(documentId: string, personId: string): Promise<void>;
  /** Eine geteilte Einstellung (`sharedSettings`, Uhrzeit der Erinnerungen) hat sich geändert, hier oder auf einem anderen Gerät. */
  onSettingsChanged(handler: () => void): () => void;
  /**
   * Schreibt JSON (alle Dokumente und Personen, mit Historie), die Markdown-Dateien und
   * optional `personen.vcf` in einen neuen Ordner; gibt den Pfad zurück.
   */
  exportAll(folder: string, files: ExportFile[], vcard?: string): Promise<string>;
  /**
   * Zielordner für `exportAll` und `saveDownload` wählen (nativer Dialog, beginnt im zuletzt gewählten
   * Ordner; die Wahl wird gespeichert). `null` bei Abbruch.
   */
  chooseExportDir(): Promise<string | null>;
  /** Eine Textdatei in den Zielordner für Exporte schreiben (nichts wird überschrieben); gibt den Pfad zurück. */
  saveDownload(name: string, text: string): Promise<string>;
  createPerson(data: PersonData): Promise<Person>;
  getPerson(id: string): Promise<LoadedPerson>;
  /**
   * Vollständigen Stand speichern (versioniert). Mit `base` (die gezeigten Angaben mit ihrer Marke, als Paar) zählen
   * nur die hier geänderten Felder. Danach gelten die Angaben **und** `heads` des Ergebnisses als nächstes Paar.
   */
  updatePerson(id: string, data: PersonData, base?: PersonBase): Promise<LoadedPerson>;
  /** Ohne Papierkorb, nach Nachname sortiert. `company: ''` = ohne Firma. */
  listPeople(query?: string, company?: string): Promise<Person[]>;
  companies(): Promise<[string, number][]>;
  departments(company?: string): Promise<[string, number][]>;
  personHistory(id: string): Promise<PersonVersion[]>;
  /** Dokumente, die die Person erwähnen, neueste Ankerzeit zuerst. */
  personDocuments(id: string): Promise<DocumentMeta[]>;
  documentPeople(documentId: string): Promise<MentionedPerson[]>;
  trashPerson(id: string): Promise<Person>;
  restorePerson(id: string): Promise<Person>;
  listTrashedPeople(): Promise<Person[]>;
  purgePerson(id: string): Promise<void>;
  /** Legt Personen an, überspringt vorhandene (gleicher Name oder gemeinsame E-Mail). */
  importPeople(people: PersonData[]): Promise<ImportResult>;
  /** `null`, wenn es kein systemweites Kürzel gibt (Browser-Vorschau). */
  quickNoteStatus(): Promise<QuickNoteStatus | null>;
  setQuickNoteShortcut(shortcut: string): Promise<QuickNoteStatus>;
  /** Meldet jeden Druck des systemweiten Kürzels mit dessen Zeitpunkt; gibt eine Abmeldefunktion zurück. */
  onQuickNote(handler: (at: number) => void): () => void;
  /** Wie `quickNoteStatus`, für das Kürzel „Neue Aufgabe“. */
  quickTaskStatus(): Promise<QuickNoteStatus | null>;
  setQuickTaskShortcut(shortcut: string): Promise<QuickNoteStatus>;
  /** Meldet jeden Druck des systemweiten Aufgaben-Kürzels (und den Tray-Eintrag). */
  onQuickTask(handler: (at: number) => void): () => void;
  /** `null` in der Browser-Vorschau (dort gibt es kein Fenster zu verstecken). */
  backgroundStatus(): Promise<BackgroundStatus | null>;
  setRunInBackground(enabled: boolean): Promise<BackgroundStatus>;
  /** Antwort auf die einmalige Frage beim ersten Schließen. */
  answerClose(choice: CloseAnswer): Promise<BackgroundStatus>;
  /** Beenden anfordern; das Backend meldet daraufhin `onQuitRequested`. */
  requestQuit(): Promise<void>;
  /**
   * Dieses Fenster hat gespeichert, was ging; `unsaved`: Etwas blieb übrig, `texts` davon, was bekannt ist,
   * `retrying`: Das Speichern wird weiter versucht. Haben alle geantwortet, wird beendet oder gefragt. Kommt noch einmal, wenn sich daran etwas ändert. `round` aus `onQuitRequested`.
   */
  quitReady(unsaved: boolean, texts: UnsavedText[], retrying: boolean, round: number): Promise<void>;
  /** Die Frage aus `onQuitQuestion` ist zu sehen. */
  quitQuestionShown(ask: number): Promise<void>;
  /** Antwort darauf: beenden, auch wenn Text verloren geht. */
  quitAnyway(): Promise<void>;
  /** Antwort darauf: nicht beenden. Das Backend meldet daraufhin `onQuitCancelled`. */
  cancelQuit(): Promise<void>;
  /** `null` in der Browser-Vorschau. */
  autostartStatus(): Promise<AutostartStatus | null>;
  /** Autostart ein-/ausschalten; beim Autostart startet die App versteckt (nur Tray). */
  setAutostart(enabled: boolean): Promise<AutostartStatus>;
  /** `null` in der Browser-Vorschau (dort gibt es keine Systembenachrichtigungen). */
  reminderSettings(): Promise<ReminderSettings | null>;
  /** Ändert nur, was angegeben ist; zurück kommt der ganze gespeicherte Stand. */
  setReminderSettings(change: Partial<ReminderSettings>): Promise<ReminderSettings>;
  /** Zeigt eine Probemeldung, um zu prüfen, ob das System Benachrichtigungen von Weile zeigt. */
  testNotification(): Promise<void>;
  /** Klick auf eine Erinnerung: Aufgabenansicht öffnen. */
  onOpenTasks(handler: () => void): () => void;
  /** Erstes Schließen: Frage anzeigen, ob die App im Hintergrund weiterlaufen soll. */
  onBackgroundAsk(handler: () => void): () => void;
  /** Das Fenster wurde versteckt. */
  onWindowHidden(handler: () => void): () => void;
  /** Die App soll beenden (geht an alle Fenster): ausstehende Änderungen speichern, dann `quitReady`. */
  onQuitRequested(handler: (round: number) => void): () => void;
  /** Dieses Fenster soll fragen, weil in einem Fenster etwas nicht gespeichert ist; `null`: ein anderes fragt. */
  onQuitQuestion(handler: (question: QuitQuestion | null) => void): () => void;
  /** Es wird doch nicht beendet: alles wieder wie vorher. Abgebrochen ist jeder Versuch mit kleinerer Nummer als `next`. */
  onQuitCancelled(handler: (next: number) => void): () => void;
  /** `null` in der Browser-Vorschau. */
  agentStatus(): Promise<AgentStatus | null>;
  setAgentAccess(enabled: boolean): Promise<AgentStatus>;
  setAgentAllowWrite(allowed: boolean): Promise<AgentStatus>;
  setAgentAllowPeople(allowed: boolean): Promise<AgentStatus>;
  setAgentAllowEdit(allowed: boolean): Promise<AgentStatus>;
  /**
   * Ein Editor lädt gleich dieses Dokument: Agenten dürfen es nicht ändern, bis `documentClosed`
   * kommt (nach der letzten Speicherung). Vor `getDocument` aufrufen.
   */
  documentOpened(id: string): Promise<void>;
  documentClosed(id: string): Promise<void>;
  setAgentPeopleDetails(allowed: boolean): Promise<AgentStatus>;
  /** Weitere Freigaben für Agenten (Papierkorb, Personen ändern, Anhänge lesen, Dateien anhängen). */
  setAgentPermission(name: AgentPermission, allowed: boolean): Promise<AgentStatus>;
  /** Ordnerdialog: Ordner, aus dem Agenten Dateien anhängen dürfen. Abbruch ändert nichts. */
  chooseAgentImportDir(): Promise<AgentStatus>;
  clearAgentImportDir(): Promise<AgentStatus>;
  renewAgentToken(): Promise<AgentStatus>;
  /** Trägt Weile in die Konfiguration von Claude Desktop ein; andere Einträge bleiben. */
  addToClaudeDesktop(): Promise<AgentStatus>;
  /** Port des MCP-Servers (1024–65535); ein laufender Server startet darauf neu. */
  setAgentPort(port: number): Promise<AgentStatus>;
  /** Zugriffsprotokoll der KI-Agenten, neueste zuerst (bleibt 90 Tage, höchstens 2000 Einträge). */
  agentLog(limit: number): Promise<AgentLogEntry[]>;
  clearAgentLog(): Promise<void>;
  /** Ein Agent hat ein Werkzeug aufgerufen (Protokoll neu laden). */
  onAgentActivity(handler: () => void): () => void;
  /** Kalender-Abos (ICS-URL). `addCalendar` ruft die Adresse ab und legt das Abo nur an, wenn das klappt. */
  listCalendars(): Promise<Calendar[]>;
  addCalendar(name: string, url: string): Promise<Calendar>;
  renameCalendar(id: string, name: string): Promise<Calendar>;
  /** Entfernt das Abo und seine Termine; angelegte Notizen bleiben. */
  removeCalendar(id: string): Promise<void>;
  /** Alle Abos jetzt abrufen (sonst beim Start und alle 30 Minuten). */
  refreshCalendars(): Promise<Calendar[]>;
  /** Termine, die `[from, to)` berühren, nach Beginn. */
  calendarEvents(from: number, to: number): Promise<CalendarEvent[]>;
  /** Merkt, dass `documentId` die Notiz zu diesem Termin ist. */
  linkEventNote(calendarId: string, uid: string, instance: number, documentId: string): Promise<void>;
  /** Die anderen Notizen zu den Terminen dieser Notiz, ohne Papierkorb. */
  eventNoteSiblings(id: string): Promise<DocumentMeta[]>;
  /** Termine haben sich geändert (Abruf, Abo entfernt, Notiz verknüpft). */
  onCalendarChanged(handler: () => void): () => void;
  /** Mail-Eingang: Einstellungen, Status des letzten Abrufs, gespeichertes Passwort. */
  mailInboxInfo(): Promise<MailInboxInfo>;
  /**
   * Speichert die Einstellungen; `password` (nicht leer) kommt in den Schlüsselbund, `null` lässt
   * das gespeicherte. Eingeschaltet folgt sofort ein Abruf im Hintergrund.
   * `turnOff`: Geräte aus `MailInboxInfo.others`, die nicht mehr abholen sollen, weil dieses es übernimmt.
   * Zählt nur beim Einschalten; wer nicht (mehr) in `others` steht, wird übergangen.
   * `wasEnabled`: War er nach dem letzten gelesenen Stand an? Dann schaltet bloßes Speichern ihn nicht wieder ein, wenn
   * ihn ein anderes Gerät inzwischen ausgeschaltet hat; das Ergebnis sagt, was gilt.
   */
  saveMailInbox(config: MailConfig, password: string | null, turnOff?: string[], wasEnabled?: boolean): Promise<MailInboxInfo>;
  /** Prüft Server und Anmeldung ohne Import; gibt die Zahl der Mails im Posteingang zurück. */
  testMailInbox(config: MailConfig, password: string | null): Promise<number>;
  /** Jetzt abrufen (sonst beim Start und alle 5 Minuten). Fehler stehen danach im Status. */
  checkMailInbox(): Promise<MailInboxInfo>;
  /** Einstellungen leeren und das Passwort löschen; angelegte Notizen bleiben. */
  removeMailInbox(): Promise<MailInboxInfo>;
  /** Einstellungen oder Status des Mail-Eingangs haben sich geändert. */
  onMailInboxChanged(handler: () => void): () => void;
  /**
   * Ein anderes Gerät hat den Mail-Eingang hier ausgeschaltet; auch, wenn das vor dem Anmelden geschah, etwa beim Start.
   * Jedes Mal einmal, und nur für einen: Zuhören soll nur das Hauptfenster.
   */
  onMailTurnedOff(handler: () => void): () => void;
  /** Ein Agent hat ein Dokument oder eine Person angelegt (ID). */
  onDocumentsChanged(handler: (id: string) => void): () => void;
  /** Können Notizen in eigenen Fenstern geöffnet werden (nur Desktop)? */
  readonly windowsSupported: boolean;
  /** Notiz in eigenem Fenster öffnen bzw. das vorhandene nach vorn holen. */
  openDocWindow(id: string): Promise<void>;
  /** Holt das Fenster einer Notiz nach vorn; `false`, wenn sie in keinem eigenen Fenster offen ist. */
  focusDocWindow(id: string): Promise<boolean>;
  /** Ist die Notiz in einem eigenen Fenster offen? */
  docWindowOpen(id: string): Promise<boolean>;
  /** Aus einem Notizfenster heraus etwas im Hauptfenster öffnen. */
  showInMain(route: MainRoute): Promise<void>;
  /** Hauptfenster: Ein Notizfenster möchte hier etwas öffnen. */
  onOpenInMain(handler: (route: MainRoute) => void): () => void;
  /** Hauptfenster: Ein Notizfenster hat diese Notiz in einem eigenen Fenster geöffnet. */
  onDocWindowOpened(handler: (id: string) => void): () => void;
  setWindowTitle(title: string): Promise<void>;
  /** Verwirft ein Dokument, das nie Inhalt hatte (kein Titel, kein Text, kein Anhang); `true`, wenn gelöscht. */
  discardIfEmpty(id: string): Promise<boolean>;
  /** Datei als Anhang speichern (gleicher Inhalt liegt nur einmal vor). */
  addAttachment(file: File): Promise<AddedAttachment>;
  /** URL zum Anzeigen eines Anhangs aus `attachment:<hash>`. */
  attachmentUrl(url: string): string;
  /** Ist die Datei des Anhangs hier? Wenn nicht: woher sie kommen kann. */
  attachmentState(hash: string): Promise<AttachmentState>;
  /** Anhang im zugehörigen Programm öffnen. */
  openAttachment(hash: string): Promise<void>;
  /** Feste Projektadresse im Standardbrowser öffnen (Website, Quellcode, Lizenz). */
  openProjectLink(which: ProjectLink): Promise<void>;
  /**
   * Sprache der Oberfläche (F24): gespeicherte Wahl und Sprache des Systems (BCP 47, z. B. `de-AT`).
   * Gilt für das Gerät, nicht für die Bibliothek.
   */
  language(): Promise<{ choice: LangChoice; system: string }>;
  /** Wahl speichern; die App (Tray, Meldungen, Dialoge) folgt sofort. */
  setLanguage(choice: LangChoice): Promise<void>;
  /**
   * Welche Bibliothek dieses Fenster zeigt, seit es geladen hat. Ist `SyncStatus.generation` größer,
   * wurde sie ersetzt: neu laden. `null` dort heißt nur, dass es gerade nicht zu erfahren ist.
   */
  libraryGeneration(): Promise<number>;
  /** Ein Befehl dieses Fensters wurde mit `library_replaced` abgelehnt: Es zeigt eine ersetzte Bibliothek. */
  onLibraryReplaced(handler: () => void): () => void;
  /** `null` in der Browser-Vorschau. */
  libraryStatus(): Promise<LibraryStatus | null>;
  /** In einen leeren Ordner verschieben (Ordnerdialog); `null` bei Abbruch. Danach neu laden. */
  moveLibrary(): Promise<LibraryStatus | null>;
  /** Vorhandene Bibliothek öffnen (`useDefault`: die im Standardordner). Danach neu laden. */
  openLibrary(useDefault: boolean): Promise<LibraryOpenResult>;
  /** Nach Rückfrage wegen fremder Sperre trotzdem öffnen. */
  confirmOpenLibrary(): Promise<LibraryOpenResult>;
  deletePreviousLibrary(): Promise<LibraryStatus>;
  revealLibrary(): Promise<void>;
  /** `null` in der Browser-Vorschau. */
  backupStatus(): Promise<BackupStatus | null>;
  backupNow(): Promise<BackupStatus>;
  /** Ist das Backup eine andere Bibliothek als die offene? Dann führt „Wieder verbinden“ nicht zu den gekoppelten Geräten zurück. */
  backupIsOtherLibrary(fileName: string): Promise<boolean>;
  /** Spielt ein Backup zurück (der aktuelle Stand wird vorher gesichert). Danach neu laden. */
  restoreBackup(fileName: string): Promise<void>;
  /** Ordnerdialog; `null` bei Abbruch. Sichert gleich in den neuen Ordner. */
  chooseBackupDir(): Promise<BackupStatus | null>;
  resetBackupDir(): Promise<BackupStatus>;
  /** Ordnerdialog für den zweiten Sicherungsort; `null` bei Abbruch. Sichert gleich und kopiert. */
  chooseSecondBackupDir(): Promise<BackupStatus | null>;
  /** Zweiten Sicherungsort abschalten (die Dateien dort bleiben). */
  resetSecondBackupDir(): Promise<BackupStatus>;
  /** Sicherung und leeren Ordner wählen, dort eine Bibliothek anlegen und wechseln. Danach neu laden. */
  createLibraryFromBackup(): Promise<LibraryOpenResult>;
  clearBackupWarnings(): Promise<void>;
  /** Ein Backup ist fehlgeschlagen (Details in `backupStatus().warnings`). */
  onBackupWarning(handler: () => void): () => void;
  /** Abgleich mit anderen Geräten. `null` in der Browser-Vorschau. Fehler der Befehle haben eine Art (`ApiError`). */
  syncStatus(): Promise<SyncStatus | null>;
  syncEnable(): Promise<SyncStatus>;
  /** Noch einmal starten, wenn er eingeschaltet ist und nicht läuft; ob es klappte, sagt der Zustand. */
  syncRetry(): Promise<SyncStatus>;
  /** Neuer Schlüssel: Alle Kopplungen enden, die Notizen bleiben. Vorher fragen. */
  syncNewKey(): Promise<SyncStatus>;
  syncSetPaused(paused: boolean): Promise<SyncStatus>;
  syncSetPort(port: number): Promise<SyncStatus>;
  /** Name, unter dem andere Geräte dieses sehen. */
  syncSetName(name: string): Promise<SyncStatus>;
  /** Fünf Minuten lang Kopplungen annehmen oder sofort keine mehr. */
  syncAllowPairing(on: boolean): Promise<SyncStatus>;
  /**
   * Kommt erst am Ende zurück, bei einem Beitritt nach Minuten. Nach `joined` neu laden.
   * `confirmed`: So viele Notizen darf ein Beitritt ersetzen; gibt es mehr, endet er mit `more_notes`.
   */
  syncConnect(target: SyncTarget, mode: SyncConnectMode, confirmed?: number): Promise<SyncConnected>;
  syncAnswerPairing(ok: boolean): Promise<void>;
  /** `syncConnect` endet danach mit `cancelled`; hier `too_late`, wenn es nicht mehr geht. */
  syncCancelConnect(): Promise<void>;
  /** Entfernt ein Gerät endgültig, auf allen Geräten. */
  syncRemovePeer(deviceId: string): Promise<SyncStatus>;
  /** Verlässt den Verbund; Namen der Geräte, auf denen dieses noch von Hand zu entfernen ist. */
  syncLeave(): Promise<string[]>;
  /** Vergleicht alles mit dem anderen Gerät und behebt Abweichungen; kann Minuten dauern. */
  syncCheck(deviceId: string): Promise<SyncCheckReport>;
  /** Schickt alles noch einmal in beide Richtungen und prüft danach. */
  syncResync(deviceId: string): Promise<SyncCheckReport>;
  /** Schreibt den letzten Prüfbericht in den Zielordner für Exporte; gibt den Pfad zurück. */
  syncSaveDiagnostic(deviceId: string): Promise<string>;
  /** `syncStatus` liefert etwas Neues. */
  onSyncChanged(handler: () => void): () => void;
  /** Ein Code ist zu vergleichen; `null`: nicht mehr. Steht auch in `SyncStatus.pairing`. */
  onSyncPairing(handler: (pairing: SyncPairing | null) => void): () => void;
  /** Eine Kopplung, die ein anderes Gerät begann, ist vorbei. */
  onSyncPairingEnded(handler: (end: SyncPairingEnd) => void): () => void;
  onSyncJoinProgress(handler: (progress: SyncJoinProgress) => void): () => void;
  /** Offene Konflikte, alle oder nur die einer Notiz bzw. Person. Neues meldet `onSyncChanged`. */
  syncConflicts(objectId?: string): Promise<ConflictView[]>;
  /**
   * Nimmt die Fassung `uid` aus `view.sides`. Ist er anderswo entschieden oder sieht er nicht mehr so aus wie in `view`,
   * scheitert sie mit `settled`, und nichts ändert sich.
   */
  syncResolveConflict(view: Pick<ConflictView, 'conflict' | 'seen'>, uid: string): Promise<void>;
  syncQuestions(): Promise<PurgeQuestionView[]>;
  /** `keep: false` löscht auf allen Geräten, aber nur, was in `view` stand. Zu spät: `settled` wie oben. */
  syncAnswerQuestion(view: Pick<PurgeQuestionView, 'question' | 'seen'>, keep: boolean): Promise<void>;
  /**
   * Von welchem Gerät kam, was dieses Fenster eben übernommen hat? `over`: die Marken davor. `null`: aus einem anderen
   * Fenster dieses Geräts.
   */
  syncAdoptedFrom(object: SyncObject, over: AdoptedOver): Promise<string | null>;
  /** Was in dieser Notiz ersetzt wurde, als zwei Fenster zugleich schrieben. Leer, wo `syncConflicts` es zur Wahl stellt. */
  syncReplaced(id: string): Promise<ReplacedVersion[]>;
  /** Eine Bearbeitung von dort hat etwas aus dem Papierkorb geholt, oder es gibt eine neue Löschfrage. Kommt einmal. */
  onSyncNotice(handler: (notice: SyncNotice) => void): () => void;
  /** Der Inhalt eines Anhangs ist da und lässt sich jetzt laden. */
  onAttachmentArrived(handler: (hash: string) => void): () => void;
}

/** Feste Adressen des Projekts für „Über Weile“. */
export type ProjectLink = 'website' | 'source' | 'license';
export type { LangChoice };

export const PROJECT_LINKS: Record<ProjectLink, string> = {
  website: 'https://weile.io',
  source: 'https://github.com/weile-io/weile',
  license: 'https://www.gnu.org/licenses/agpl-3.0.html',
};
