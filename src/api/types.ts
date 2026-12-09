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

export type CloseAnswer = 'background' | 'quit' | 'cancel';

/** Zugang für KI-Agenten über MCP (nur Desktop). */
export interface AgentStatus {
  /** Eingeschaltet (Einstellung); `running` sagt, ob der Server tatsächlich läuft. */
  enabled: boolean;
  running: boolean;
  /** Agenten dürfen neue Dokumente anlegen (bestehende nie ändern). */
  allowWrite: boolean;
  port: number;
  /** z. B. `http://127.0.0.1:47321/mcp`, solange der Server läuft. */
  url: string | null;
  token: string | null;
  error: string | null;
}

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
  near(id: string, windowMs: number): Promise<NearDocument[]>;
  parallel(id: string): Promise<ParallelDocument[]>;
  backlinks(id: string): Promise<DocumentMeta[]>;
  search(query: string): Promise<SearchHit[]>;
  suggestDocuments(query: string, around: number, exclude?: string): Promise<DocumentMeta[]>;
  allTags(): Promise<[string, number][]>;
  trash(id: string): Promise<DocumentMeta>;
  restore(id: string): Promise<DocumentMeta>;
  listTrash(): Promise<DocumentMeta[]>;
  purge(id: string): Promise<void>;
  emptyTrash(): Promise<number>;
  getSetting<T = unknown>(key: string): Promise<T | null>;
  setSetting(key: string, value: unknown): Promise<void>;
  /** Schreibt JSON (alle Dokumente, mit Historie) und die Markdown-Dateien in einen neuen Ordner; gibt den Pfad zurück. */
  exportAll(folder: string, files: ExportFile[]): Promise<string>;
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
  renewAgentToken(): Promise<AgentStatus>;
  /** Ein Agent hat ein Dokument angelegt (ID). */
  onDocumentsChanged(handler: (id: string) => void): () => void;
}
