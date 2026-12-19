import type { LangChoice } from '../i18n';
// Spiegel der Rust-Typen aus crates/weile-core/src/model.rs (serde camelCase).

/** Ein Block im BlockNote-JSON-Format (`editor.document`). */
export interface BlockJson {
  id: string;
  type: string;
  props: Record<string, unknown>;
  content?: unknown;
  children: BlockJson[];
}

/** Notiz (hängt an einer Ankerzeit, steht in der Timeline) oder Thema (allgemein gültig, ohne Zeitpunkt). */
export type DocumentKind = 'note' | 'topic';

export interface DocumentMeta {
  id: string;
  title: string;
  /** Unix-Millisekunden UTC. */
  anchorAt: number;
  /** IANA-Zeitzone, z. B. "Europe/Berlin". */
  anchorTz: string;
  snippet: string;
  tags: string[];
  createdAt: number;
  updatedAt: number;
  deletedAt: number | null;
  /** Anzahl offener Aufgaben im Dokument. */
  openTasks: number;
  /** Früheste Fälligkeit einer offenen Aufgabe (ms UTC; ganztägig: Tagesbeginn). */
  nextDueAt: number | null;
  nextDueAllDay: boolean;
  kind: DocumentKind;
  /** Von einem KI-Agenten angelegt (über MCP). */
  agentCreated?: boolean;
  /** Letzte Änderung durch einen KI-Agenten (ms UTC). */
  agentChangedAt?: number | null;
}

/** Ein Thema in der Themenliste: das Dokument und die Notizen, die darauf verweisen. */
export interface TopicSummary extends DocumentMeta {
  /** Anzahl der Notizen (nicht im Papierkorb), die das Thema per `@` verlinken. */
  mentions: number;
  /** Späteste Ankerzeit dieser Notizen. */
  lastMentionAt: number | null;
}

export interface DocumentData extends DocumentMeta {
  blocks: BlockJson[];
}

export interface SaveResult {
  created: string[];
  updated: string[];
  deleted: string[];
  structureChanged: boolean;
}

/** Eine Fassung eines Blocks; `block` ohne Kinder, `null` bei einer Löschung. */
export interface BlockVersion {
  versionId: number;
  at: number;
  until: number;
  deleted: boolean;
  block: BlockJson | null;
  /** Diese Fassung hat ein KI-Agent geschrieben. */
  byAgent?: boolean;
}

/** Daten der Graphansicht: Dokumente und Personen mit ihren Verbindungen (je Paar einmal). */
export interface GraphData {
  documents: DocumentMeta[];
  people: { id: string; displayName: string }[];
  /** [Quelle, Ziel] */
  links: [string, string][];
  /** [Dokument, Tag] */
  tags: [string, string][];
  /** [Dokument, Person] */
  mentions: [string, string][];
}

export interface HistoryPoint {
  at: number;
}

export interface NearDocument extends DocumentMeta {
  deltaMs: number;
  sharedTags: string[];
  /** Anzeigenamen der Personen, die in beiden Dokumenten erwähnt sind. */
  sharedPeople: string[];
}

export interface ParallelDocument extends DocumentMeta {
  from: number;
  to: number;
}

/**
 * Phase einer Aufgabe auf dem Board, abgeleitet aus Haken und Status-Chip im Block:
 * offen, in Arbeit, wartet (auf jemanden/etwas), erledigt, archiviert.
 */
export type TaskStatus = 'open' | 'inProgress' | 'pending' | 'closed' | 'archived';

/** Eine Aufgabe: ein Checklisten-Block (`checkListItem`) in einem Dokument. */
export interface Task {
  documentId: string;
  blockId: string;
  text: string;
  checked: boolean;
  /** Seit wann abgehakt (ms UTC); `null` bei offenen Aufgaben. */
  checkedAt: number | null;
  /** Fälligkeit (ms UTC); bei ganztägig der Beginn des lokalen Tags. */
  dueAt: number | null;
  dueAllDay: boolean;
  status: TaskStatus;
  document: DocumentMeta;
}

/** Neue Fälligkeit einer Aufgabe; `tz` = IANA-Zone, in der sie gemeint ist. */
/** Änderung an einer Aufgabe außerhalb ihres Editors (Rust: `blocks::TaskEdit`). */
export type TaskEdit = { kind: 'status'; status: TaskStatus } | { kind: 'due'; due: DueInput | null };

export interface DueInput {
  at: number;
  allDay: boolean;
  tz: string;
}

/** Markierung der Treffer in `SearchHit.excerpt` (wie `HIT_START`/`HIT_END` im Rust-Kern). */
export const HIT_START = '\u0002';
export const HIT_END = '\u0003';

export interface SearchHit extends DocumentMeta {
  /** Auszug um den Treffer; Treffer sind mit HIT_START … HIT_END markiert. */
  excerpt: string;
}

/** Eine Markdown-Datei des Exports (Name ohne Endung). */
export interface ExportFile {
  id: string;
  name: string;
  markdown: string;
}

export interface ListOptions {
  from?: number;
  to?: number;
  tag?: string;
}

// ---------------------------------------------------------------- Kalender-Abos

export interface Attendee {
  name: string;
  /** Kleingeschrieben; leer ohne Adresse. */
  email: string;
}

/** Ein Kalender-Abo (ICS-URL). */
export interface Calendar {
  id: string;
  name: string;
  /** Enthält oft ein Geheimnis (privater Link): nur gekürzt anzeigen. */
  url: string;
  createdAt: number;
  /** Letzter erfolgreicher Abruf. */
  fetchedAt: number | null;
  /** Fehler des letzten Abrufs, leer wenn er geklappt hat. */
  error: string;
  warnings: string[];
  /** Gespeicherte Termine. */
  events: number;
}

/** Mail-Eingang (F11): Einstellungen ohne Passwort (das liegt im Schlüsselbund des Systems). */
export interface MailConfig {
  enabled: boolean;
  /** IMAP-Server, z. B. `imap.example.org`. */
  host: string;
  /** IMAP über TLS, meist 993. */
  port: number;
  username: string;
  /** Nur Mails von diesen Adressen werden Notizen (kleingeschrieben). */
  allowedSenders: string[];
}

/** Eine nicht importierte Mail des letzten Abrufs. */
export interface MailRejected {
  /** Laut `From` (kann gefälscht sein). */
  sender: string;
  reason: string;
}

export interface MailStatus {
  /** Letzter Abruf, ob erfolgreich oder nicht. */
  checkedAt: number | null;
  /** Fehler des letzten Abrufs, leer wenn er geklappt hat. */
  error: string;
  /** Beim letzten Abruf angelegte Notizen. */
  lastImported: number;
  lastRejected: MailRejected[];
}

export interface MailInboxInfo {
  config: MailConfig;
  status: MailStatus;
  /** Liegt für dieses Konto ein Passwort im Schlüsselbund? */
  hasPassword: boolean;
  /** Fehler beim Zugriff auf den Schlüsselbund. */
  keyringError: string | null;
  /** Bisher importierte Mails. */
  importedTotal: number;
  /** Ordner auf dem Server, in die Weile Mails nach dem Abruf verschiebt. */
  importedFolder: string;
  rejectedFolder: string;
}

/** Ein Termin (bei Serien: ein Vorkommen). `calendarId` + `uid` + `instance` ist der Schlüssel. */
export interface CalendarEvent {
  calendarId: string;
  calendarName: string;
  uid: string;
  /** Ursprünglicher Beginn bei Serien, sonst 0. */
  instance: number;
  startAt: number;
  endAt: number;
  allDay: boolean;
  tz: string;
  summary: string;
  location: string;
  description: string;
  attendees: Attendee[];
  /** Notiz zu diesem Termin, falls angelegt (nicht im Papierkorb). */
  noteId: string | null;
}

// ---------------------------------------------------------------- Personen

export interface LabeledValue {
  label: string;
  value: string;
}

export interface PostalAddress {
  label: string;
  street: string;
  postalCode: string;
  city: string;
  region: string;
  country: string;
}

/** Bearbeitbare Angaben zu einer Person (alle Felder optional = leer). */
export interface PersonData {
  /** Anrede bzw. akademischer Titel, z. B. „Dr.“. */
  prefix: string;
  firstName: string;
  lastName: string;
  nickname: string;
  company: string;
  department: string;
  /** Position/Funktion. */
  jobTitle: string;
  emails: LabeledValue[];
  phones: LabeledValue[];
  addresses: PostalAddress[];
  urls: LabeledValue[];
  /** `''`, `'JJJJ-MM-TT'` oder `'--MM-TT'` (Jahr unbekannt). */
  birthday: string;
  note: string;
}

export interface Person extends PersonData {
  id: string;
  displayName: string;
  createdAt: number;
  updatedAt: number;
  deletedAt: number | null;
  /** Von einem KI-Agenten angelegt (über MCP). */
  agentCreated?: boolean;
}

export interface PersonVersion {
  /** Beginn der (ggf. zusammengefassten) Bearbeitung. */
  validFrom: number;
  lastEdit: number;
  data: PersonData;
  deletedAt: number | null;
}

export interface MentionedPerson {
  person: Person;
  /** Stand zur Ankerzeit des Dokuments (nach Bearbeitungszeit), falls damals schon erfasst. */
  then: PersonData | null;
}

export interface ImportResult {
  created: Person[];
  skipped: { name: string; reason: string }[];
}

/** Systemweites Kürzel für die Schnellnotiz (nur Desktop). */
export interface QuickNoteStatus {
  /** Tauri-Schreibweise, z. B. `CommandOrControl+Alt+N`. */
  shortcut: string;
  active: boolean;
  error: string | null;
  note: string | null;
}

/** Verhalten beim Schließen des Fensters (nur Desktop). */
export interface BackgroundStatus {
  /** Schließen versteckt nur das Fenster, die App läuft im Hintergrund weiter. */
  enabled: boolean;
  /** Die einmalige Frage beim ersten Schließen ist beantwortet. */
  asked: boolean;
}

/** Autostart beim Anmelden (nur Desktop). Der Eintrag liegt beim Betriebssystem. */
export interface AutostartStatus {
  enabled: boolean;
  /** Hinweis, z. B. in der Entwicklungsversion. */
  note: string | null;
}

/** Erinnerungen an fällige Aufgaben (nur Desktop). */
export interface ReminderSettings {
  enabled: boolean;
  /** Uhrzeit für ganztägige Fälligkeiten, `HH:MM`. */
  allDayTime: string;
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

/** Ein gespeicherter Anhang (F23). */
export interface Attachment {
  hash: string;
  name: string;
  mime: string;
  size: number;
  createdAt: number;
}

export interface AddedAttachment {
  attachment: Attachment;
  /** `attachment:<hash>` für die `url` des Blocks. */
  url: string;
  /** Aufnahmezeit aus EXIF: `2024-07-14T18:22:05` (Ortszeit) oder mit Versatz `…+02:00`. */
  takenAt: string | null;
}

/** Bibliotheksordner (F22): Datenbank, Anhänge und Backups (nur Desktop). */
export interface LibraryStatus {
  dir: string;
  isDefault: boolean;
  /** z. B. „Dropbox“, wenn der Ordner in einem Sync-Dienst liegt (Warnung). */
  syncService: string | null;
  /** Alter Ordner nach einem Umzug, zum Löschen angeboten. */
  previous: string | null;
  /** Im Standardordner liegt (noch) eine Bibliothek. */
  defaultHasLibrary: boolean;
  host: string;
}

export type LibraryOpenResult =
  | { kind: 'opened'; status: LibraryStatus }
  | { kind: 'locked'; dir: string; host: string; since: string }
  | { kind: 'cancelled' };

/** Anlass eines Backups. */
export type BackupReason = 'daily' | 'beforeMigration' | 'beforeRestore' | 'manual' | 'beforeMove';

export interface BackupInfo {
  fileName: string;
  createdAt: number;
  size: number;
  reason: BackupReason;
}

/** Backups der Datenbank (nur Desktop). */
export interface BackupStatus {
  /** Zielordner (gewählt oder Standard `backups/` neben der Datenbank). */
  dir: string;
  isDefault: boolean;
  /** Neueste zuerst; jedes ist beim Anlegen mit `integrity_check` geprüft. */
  backups: BackupInfo[];
  /** Fehler seit dem Start (z. B. tägliches Backup fehlgeschlagen). */
  warnings: string[];
}

/** Zugang für KI-Agenten über MCP (nur Desktop). */
/** Was ein Werkzeugaufruf an den Agenten gegeben hat (Titel bzw. Name wie jetzt). */
export interface AgentLogRef {
  id: string;
  kind: 'note' | 'topic' | 'person';
  label: string;
  /** Ankerzeit (nur Dokumente): Notizen ohne Titel heißen nach ihrem Zeitpunkt. */
  anchorAt: number | null;
  /** Liegt im Papierkorb. */
  deleted: boolean;
  /** Privat markiert: Der Agent hat nur die ID gesehen (z. B. in einem Link), nicht den Inhalt. */
  private: boolean;
}

/** Ein Eintrag im Zugriffsprotokoll der KI-Agenten. */
export interface AgentLogEntry {
  id: number;
  at: number;
  /** Werkzeug, z. B. `search_notes`. */
  tool: string;
  /** Angaben des Aufrufs als JSON (gekürzt). */
  args: string;
  ok: boolean;
  refs: AgentLogRef[];
}

export interface AgentStatus {
  /** Eingeschaltet (Einstellung); `running` sagt, ob der Server tatsächlich läuft. */
  enabled: boolean;
  running: boolean;
  /** Agenten dürfen neue Notizen und Themen anlegen. */
  allowWrite: boolean;
  /** Agenten dürfen neue Personen anlegen. */
  allowPeople: boolean;
  /** Agenten dürfen bestehende Dokumente ändern (Aufgaben, Text anhängen), nicht aber offene. */
  allowEdit: boolean;
  /** Agenten dürfen Kontaktdaten von Personen lesen (E-Mail, Telefon, Adresse, Geburtstag, Notiz). */
  peopleDetails: boolean;
  /** Agenten dürfen Dokumente in den Papierkorb legen (nie endgültig löschen). */
  allowTrash: boolean;
  /** Agenten dürfen bestehende Personen ändern. */
  allowPeopleEdit: boolean;
  /** Agenten dürfen den Inhalt von Anhängen lesen (bis 10 MB). */
  allowFilesRead: boolean;
  /** Agenten dürfen Dateien an Dokumente hängen. */
  allowFiles: boolean;
  /** Ordner, aus dem Agenten Dateien per Pfad anhängen dürfen; sonst nur kleine Dateien direkt. */
  importDir: string | null;
  port: number;
  /** Standardport dieser Umgebung: 47321 (PROD), 47322 (TEST), 47323 (DEV). */
  defaultPort: number;
  /** z. B. `http://127.0.0.1:47321/mcp`, solange der Server läuft. */
  url: string | null;
  token: string | null;
  error: string | null;
}

export type AgentPermission = 'trash' | 'peopleEdit' | 'filesRead' | 'files';

/** Alles, was das Frontend vom Backend braucht. Umsetzungen: Tauri (echt) und In-Memory (Browser/Tests). */
export interface WeileApi {
  createDocument(tz: string, anchorAt?: number): Promise<DocumentMeta>;
  getDocument(id: string): Promise<DocumentData>;
  saveDocument(id: string, blocks: BlockJson[]): Promise<SaveResult>;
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
  setTitle(id: string, title: string): Promise<DocumentMeta>;
  setAnchor(id: string, anchorAt: number, tz: string): Promise<DocumentMeta>;
  /** Notizen für die Timeline (ohne Themen), neueste Ankerzeit zuerst. */
  listDocuments(opts?: ListOptions): Promise<DocumentMeta[]>;
  /** Legt ein Thema an (Dokument ohne Zeitpunkt, nicht in der Timeline). */
  createTopic(tz: string, title: string): Promise<DocumentMeta>;
  /** Notiz in Thema umwandeln oder umgekehrt; Ankerzeit und Inhalt bleiben. */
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
  trash(id: string): Promise<DocumentMeta>;
  restore(id: string): Promise<DocumentMeta>;
  listTrash(): Promise<DocumentMeta[]>;
  purge(id: string): Promise<void>;
  emptyTrash(): Promise<number>;
  getSetting<T = unknown>(key: string): Promise<T | null>;
  setSetting(key: string, value: unknown): Promise<void>;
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
  getPerson(id: string): Promise<Person>;
  /** Vollständigen Stand speichern (versioniert). */
  updatePerson(id: string, data: PersonData): Promise<Person>;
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
  /** Sofort beenden (nach dem Speichern). */
  quitApp(): Promise<void>;
  /** `null` in der Browser-Vorschau. */
  autostartStatus(): Promise<AutostartStatus | null>;
  /** Autostart ein-/ausschalten; beim Autostart startet die App versteckt (nur Tray). */
  setAutostart(enabled: boolean): Promise<AutostartStatus>;
  /** `null` in der Browser-Vorschau (dort gibt es keine Systembenachrichtigungen). */
  reminderSettings(): Promise<ReminderSettings | null>;
  setReminderSettings(settings: ReminderSettings): Promise<ReminderSettings>;
  /** Zeigt eine Probemeldung, um zu prüfen, ob das System Benachrichtigungen von Weile zeigt. */
  testNotification(): Promise<void>;
  /** Klick auf eine Erinnerung: Aufgabenansicht öffnen. */
  onOpenTasks(handler: () => void): () => void;
  /** Erstes Schließen: Frage anzeigen, ob die App im Hintergrund weiterlaufen soll. */
  onBackgroundAsk(handler: () => void): () => void;
  /** Das Fenster wurde versteckt. */
  onWindowHidden(handler: () => void): () => void;
  /** Die App soll beenden: ausstehende Änderungen speichern, dann `quitApp`. */
  onQuitRequested(handler: () => void): () => void;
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
  /** Termine haben sich geändert (Abruf, Abo entfernt, Notiz verknüpft). */
  onCalendarChanged(handler: () => void): () => void;
  /** Mail-Eingang: Einstellungen, Status des letzten Abrufs, gespeichertes Passwort. */
  mailInboxInfo(): Promise<MailInboxInfo>;
  /**
   * Speichert die Einstellungen; `password` (nicht leer) kommt in den Schlüsselbund, `null` lässt
   * das gespeicherte. Eingeschaltet folgt sofort ein Abruf im Hintergrund.
   */
  saveMailInbox(config: MailConfig, password: string | null): Promise<MailInboxInfo>;
  /** Prüft Server und Anmeldung ohne Import; gibt die Zahl der Mails im Posteingang zurück. */
  testMailInbox(config: MailConfig, password: string | null): Promise<number>;
  /** Jetzt abrufen (sonst beim Start und alle 5 Minuten). Fehler stehen danach im Status. */
  checkMailInbox(): Promise<MailInboxInfo>;
  /** Einstellungen leeren und das Passwort löschen; angelegte Notizen bleiben. */
  removeMailInbox(): Promise<MailInboxInfo>;
  /** Einstellungen oder Status des Mail-Eingangs haben sich geändert. */
  onMailInboxChanged(handler: () => void): () => void;
  /** Ein Agent hat ein Dokument oder eine Person angelegt (ID). */
  onDocumentsChanged(handler: (id: string) => void): () => void;
  /** Können Notizen in eigenen Fenstern geöffnet werden (nur Desktop)? */
  readonly windowsSupported: boolean;
  /** Notiz in eigenem Fenster öffnen bzw. das vorhandene nach vorn holen. */
  openDocWindow(id: string): Promise<void>;
  /** Holt das Fenster einer Notiz nach vorn; `false`, wenn sie in keinem eigenen Fenster offen ist. */
  focusDocWindow(id: string): Promise<boolean>;
  /** Aus einem Notizfenster heraus etwas im Hauptfenster öffnen. */
  showInMain(route: MainRoute): Promise<void>;
  /** Hauptfenster: Ein Notizfenster möchte hier etwas öffnen. */
  onOpenInMain(handler: (route: MainRoute) => void): () => void;
  setWindowTitle(title: string): Promise<void>;
  /** Andere Fenster über eine Änderung informieren (Timeline neu laden). */
  notifyDocumentsChanged(id: string): Promise<void>;
  /** Verwirft ein Dokument, das nie Inhalt hatte (kein Titel, kein Text, kein Anhang); `true`, wenn gelöscht. */
  discardIfEmpty(id: string): Promise<boolean>;
  /** Datei als Anhang speichern (gleicher Inhalt liegt nur einmal vor). */
  addAttachment(file: File): Promise<AddedAttachment>;
  /** URL zum Anzeigen eines Anhangs aus `attachment:<hash>`. */
  attachmentUrl(url: string): string;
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
  /** Spielt ein Backup zurück (der aktuelle Stand wird vorher gesichert). Danach neu laden. */
  restoreBackup(fileName: string): Promise<void>;
  /** Ordnerdialog; `null` bei Abbruch. Sichert gleich in den neuen Ordner. */
  chooseBackupDir(): Promise<BackupStatus | null>;
  resetBackupDir(): Promise<BackupStatus>;
  clearBackupWarnings(): Promise<void>;
  /** Ein Backup ist fehlgeschlagen (Details in `backupStatus().warnings`). */
  onBackupWarning(handler: () => void): () => void;
}

/** Feste Adressen des Projekts für „Über Weile“. */
export type ProjectLink = 'website' | 'source' | 'license';
export type { LangChoice };

export const PROJECT_LINKS: Record<ProjectLink, string> = {
  website: 'https://weile.io',
  source: 'https://github.com/weile-io/weile',
  license: 'https://www.gnu.org/licenses/agpl-3.0.html',
};
