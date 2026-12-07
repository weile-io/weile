// Spiegel der Rust-Typen aus crates/context-core/src/model.rs (serde camelCase).

/** Ein Block im BlockNote-JSON-Format (`editor.document`). */
export interface BlockJson {
  id: string;
  type: string;
  props: Record<string, unknown>;
  content?: unknown;
  children: BlockJson[];
}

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
}

export interface HistoryPoint {
  at: number;
}

export interface NearDocument extends DocumentMeta {
  deltaMs: number;
  sharedTags: string[];
}

export interface ParallelDocument extends DocumentMeta {
  from: number;
  to: number;
}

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
  document: DocumentMeta;
}

/** Neue Fälligkeit einer Aufgabe; `tz` = IANA-Zone, in der sie gemeint ist. */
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

/** Alles, was das Frontend vom Backend braucht. Umsetzungen: Tauri (echt) und In-Memory (Browser/Tests). */
export interface ContextApi {
  createDocument(tz: string, anchorAt?: number): Promise<DocumentMeta>;
  getDocument(id: string): Promise<DocumentData>;
  saveDocument(id: string, blocks: BlockJson[]): Promise<SaveResult>;
  setTitle(id: string, title: string): Promise<DocumentMeta>;
  setAnchor(id: string, anchorAt: number, tz: string): Promise<DocumentMeta>;
  listDocuments(opts?: ListOptions): Promise<DocumentMeta[]>;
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
  search(query: string): Promise<SearchHit[]>;
  suggestDocuments(query: string, around: number, exclude?: string): Promise<DocumentMeta[]>;
  allTags(): Promise<[string, number][]>;
  /**
   * Aufgaben aller Dokumente außerhalb des Papierkorbs: zuerst die offenen (Dokument nach Ankerzeit,
   * neueste zuerst; darin in Dokument-Reihenfolge), mit `includeDone` danach die zuletzt erledigten.
   */
  listTasks(includeDone: boolean): Promise<Task[]>;
  /** Hakt eine Aufgabe ab oder öffnet sie wieder; landet wie jede Bearbeitung in der Historie. */
  setTaskChecked(documentId: string, blockId: string, checked: boolean): Promise<SaveResult>;
  /** Setzt die Fälligkeit (ersetzt ein vorhandenes `due`-Element im Block) oder entfernt sie mit `null`. */
  setTaskDue(documentId: string, blockId: string, due: DueInput | null): Promise<SaveResult>;
  trash(id: string): Promise<DocumentMeta>;
  restore(id: string): Promise<DocumentMeta>;
  listTrash(): Promise<DocumentMeta[]>;
  purge(id: string): Promise<void>;
  emptyTrash(): Promise<number>;
  getSetting<T = unknown>(key: string): Promise<T | null>;
  setSetting(key: string, value: unknown): Promise<void>;
  /** Schreibt JSON (alle Dokumente, mit Historie) und die Markdown-Dateien in einen neuen Ordner; gibt den Pfad zurück. */
  exportAll(folder: string, files: ExportFile[]): Promise<string>;
  /**
   * Zielordner für `exportAll` wählen (nativer Dialog, beginnt im zuletzt gewählten Ordner; die
   * Wahl wird gespeichert). `null` bei Abbruch.
   */
  chooseExportDir(): Promise<string | null>;
  /** `null`, wenn es kein systemweites Kürzel gibt (Browser-Vorschau). */
  quickNoteStatus(): Promise<QuickNoteStatus | null>;
  setQuickNoteShortcut(shortcut: string): Promise<QuickNoteStatus>;
  /** Meldet jeden Druck des systemweiten Kürzels mit dessen Zeitpunkt; gibt eine Abmeldefunktion zurück. */
  onQuickNote(handler: (at: number) => void): () => void;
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
  /** Zeigt eine Probemeldung, um zu prüfen, ob das System Benachrichtigungen von context zeigt. */
  testNotification(): Promise<void>;
  /** Klick auf eine Erinnerung: Aufgabenansicht öffnen. */
  onOpenTasks(handler: () => void): () => void;
  /** Erstes Schließen: Frage anzeigen, ob die App im Hintergrund weiterlaufen soll. */
  onBackgroundAsk(handler: () => void): () => void;
  /** Das Fenster wurde versteckt. */
  onWindowHidden(handler: () => void): () => void;
  /** Die App soll beenden: ausstehende Änderungen speichern, dann `quitApp`. */
  onQuitRequested(handler: () => void): () => void;
}
