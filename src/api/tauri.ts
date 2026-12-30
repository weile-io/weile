import { convertFileSrc, invoke, type InvokeArgs, type InvokeOptions } from '@tauri-apps/api/core';
import { listen, type Options } from '@tauri-apps/api/event';
import { getCurrentWindow } from '@tauri-apps/api/window';
import type { QuitQuestion, SyncFailure, SyncFailureKind, SyncNotice } from './generated';
import type { BlockJson, TaskEdit, WeileApi } from './types';

/** listen() meldet sich asynchron an; wer vorher abmeldet, wird danach sofort wieder abgemeldet. */
function on<T>(event: string, handler: (payload: T) => void, ready?: () => void, options?: Options): () => void {
  let unlisten: (() => void) | null = null;
  let gone = false;
  void listen<T>(event, (e) => handler(e.payload), options).then((u) => {
    if (gone) return u();
    unlisten = u;
    ready?.();
  });
  return () => {
    gone = true;
    unlisten?.();
  };
}

/**
 * Datenbank-Commands, die in src-tauri/src/lib.rs als `#[tauri::command(async)]` im Thread-Pool
 * laufen (nicht auf dem Main-Thread, der sonst Tastatureingaben im Editor aufhält).
 */
export const ORDERED_COMMANDS: ReadonlySet<string> = new Set([
  'create_document',
  'create_topic',
  'create_canvas',
  'set_kind',
  'list_topics',
  'document_meta',
  'get_document',
  'save_document',
  'append_blocks',
  'set_title',
  'set_anchor',
  'list_documents',
  'history',
  'document_at',
  'restore_version',
  'block_history',
  'restore_block',
  'near',
  'parallel',
  'backlinks',
  'graph',
  'search',
  'suggest_documents',
  'all_tags',
  'set_task_due',
  'list_links',
  'link_collection',
  'edit_link',
  'delete_link',
  'list_tasks',
  'set_task_checked',
  'set_task_status',
  'list_archived_tasks',
  'archive_closed_tasks',
  'trash',
  'restore',
  'list_trash',
  'purge',
  'empty_trash',
  'get_setting',
  'set_setting',
  'shared_settings',
  'set_context_window',
  'set_my_email',
  'hide_unlinked',
  'discard_if_empty',
  'create_person',
  'get_person',
  'update_person',
  'list_people',
  'companies',
  'departments',
  'person_history',
  'person_documents',
  'document_people',
  'trash_person',
  'restore_person',
  'list_trashed_people',
  'purge_person',
  'import_people',
  'agent_log',
  'clear_agent_log',
  'reminder_settings',
  'library_generation',
]);

/** Fehler mit Art (`SyncFailure`): Sync-Befehle, „beschäftigt“, ersetzte Bibliothek. */
export class ApiError extends Error {
  readonly kind: SyncFailureKind;
  /** Name des Geräts, auf dem dieses noch von Hand zu entfernen ist. */
  readonly stillPaired: string | null;
  /** Kennung des gekoppelten Geräts, das abgewiesen hat. */
  readonly peer: string | null;

  constructor(e: SyncFailure) {
    super(e.message);
    this.name = 'ApiError';
    this.kind = e.kind;
    this.stillPaired = e.stillPaired;
    this.peer = e.peer;
  }

  /** Wie die übrigen Fehler der Befehle, die nur Text sind. */
  toString() {
    return this.message;
  }
}

function isFailure(e: unknown): e is SyncFailure {
  return typeof e === 'object' && e !== null && 'kind' in e && 'message' in e;
}

const replaced = new Set<() => void>();
let generation: Promise<number> | null = null;

/**
 * Welche Bibliothek dieses Fenster zeigt. Einmal gefragt, vor dem ersten anderen Befehl: Was danach
 * geladen wird, stammt aus dieser oder einer neueren. Bleibt bis zum Neuladen gleich.
 */
function libraryGeneration(): Promise<number> {
  generation ??= invoke<number>('library_generation').catch((e: unknown) => {
    // Die Bibliothek ist noch nicht offen (Rückfrage beim Start): beim nächsten Mal wieder.
    generation = null;
    throw e;
  });
  return generation;
}

/**
 * Schickt die Zahl der Bibliothek mit. Ist inzwischen eine andere offen, lehnt die App jedes Schreiben
 * mit `library_replaced` ab, statt darin zu überschreiben, was dieses Fenster nie gesehen hat.
 */
async function send<T>(cmd: string, args?: InvokeArgs, options?: InvokeOptions): Promise<T> {
  const library = await libraryGeneration().catch(() => null);
  // Ein einfaches Objekt, kein `Headers`: Der Ersatzweg von Tauri (postMessage) macht daraus JSON.
  const headers: Record<string, string> = Object.fromEntries(new Headers(options?.headers));
  if (library !== null) headers['x-library'] = String(library);
  try {
    return await invoke<T>(cmd, args, { ...options, headers });
  } catch (e) {
    if (isFailure(e) && e.kind === 'library_replaced') replaced.forEach((h) => h());
    throw isFailure(e) && !(e instanceof Error) ? new ApiError(e) : e;
  }
}

let queue: Promise<unknown> = Promise.resolve();

/**
 * Ruft einen Command auf. Datenbank-Commands laufen nacheinander in der Reihenfolge ihres Aufrufs,
 * wie früher auf dem Main-Thread: Im Thread-Pool könnte sonst z. B. ein älteres Speichern ein
 * neueres überholen.
 */
function call<T>(cmd: string, args?: InvokeArgs, options?: InvokeOptions): Promise<T> {
  if (!ORDERED_COMMANDS.has(cmd)) return send<T>(cmd, args, options);
  const p = queue.then(() => send<T>(cmd, args, options));
  queue = p.catch(() => {});
  return p;
}

/** Meldet dieses Fenster für `quit-requested` an. Antwort: Nummer des Versuchs zu beenden, und ob er schon läuft. */
const quitListening = (then: (answer: [round: number, quitting: boolean]) => void) =>
  void call<[number, boolean]>('quit_listening').then(then, () => {}); // Bibliothek noch nicht offen; danach lädt die Seite neu

/** Echte Umsetzung: ruft die Commands in src-tauri/src/lib.rs auf. */
export const tauriApi: WeileApi = {
  createDocument: (tz, anchorAt) => call('create_document', { tz, anchorAt: anchorAt ?? null }),
  documentMeta: (id) => call('document_meta', { id }),
  getDocument: (id, opts) => call('get_document', { id, forEditor: opts?.forEditor ?? false }),
  saveDocument: (id, blocks, base) => call('save_document', { id, blocks, base: base ?? null }),
  appendBlocks: (id, blocks) => call('append_blocks', { id, blocks }),
  onBlocksAppended: (handler) => on<{ id: string; blocks: BlockJson[] }>('blocks-appended', handler),
  onTaskEdited: (handler) => on<{ id: string; blockId: string; edit: TaskEdit }>('task-edited', handler),
  setTitle: (id, title, base) => call('set_title', { id, title, base: base ?? null }),
  setAnchor: (id, anchorAt, tz) => call('set_anchor', { id, anchorAt, tz }),
  listDocuments: (opts = {}) =>
    call('list_documents', { from: opts.from ?? null, to: opts.to ?? null, tag: opts.tag ?? null }),
  createTopic: (tz, title) => call('create_topic', { tz, title }),
  createCanvas: (tz) => call('create_canvas', { tz }),
  setKind: (id, kind) => call('set_kind', { id, kind }),
  listTopics: () => call('list_topics'),
  history: (id) => call('history', { id }),
  documentAt: (id, at) => call('document_at', { id, at }),
  restoreVersion: (id, at) => call('restore_version', { id, at }),
  blockHistory: (id, blockId) => call('block_history', { id, blockId }),
  restoreBlock: (id, versionId) => call('restore_block', { id, versionId }),
  near: (id, windowMs) => call('near', { id, windowMs }),
  parallel: (id) => call('parallel', { id }),
  backlinks: (id) => call('backlinks', { id }),
  graph: () => call('graph'),
  search: (query) => call('search', { query }),
  suggestDocuments: (query, around, exclude) =>
    call('suggest_documents', { query, around, exclude: exclude ?? null }),
  allTags: () => call('all_tags'),
  listTasks: (includeDone) => call('list_tasks', { includeDone }),
  setTaskChecked: (documentId, blockId, checked) => call('set_task_checked', { documentId, blockId, checked }),
  setTaskDue: (documentId, blockId, due) => call('set_task_due', { documentId, blockId, due }),
  listLinks: () => call('list_links'),
  linkCollection: (tz, title) => call('link_collection', { tz, title }),
  editLink: (documentId, blockId, link) => call('edit_link', { documentId, blockId, link }),
  deleteLink: (documentId, blockId) => call('delete_link', { documentId, blockId }),
  fetchPage: (url) => call('fetch_page', { url }),
  openLink: (url) => call('open_link', { url }),
  setTaskStatus: (documentId, blockId, status) => call('set_task_status', { documentId, blockId, status }),
  listArchivedTasks: () => call('list_archived_tasks'),
  archiveClosedTasks: () => call('archive_closed_tasks'),
  trash: (id) => call('trash', { id }),
  restore: (id) => call('restore', { id }),
  listTrash: () => call('list_trash'),
  purge: (id) => call('purge', { id }),
  emptyTrash: () => call('empty_trash'),
  getSetting: (key) => call('get_setting', { key }),
  setSetting: (key, value) => call('set_setting', { key, value }),
  sharedSettings: () => call('shared_settings'),
  setContextWindow: (hours) => call('set_context_window', { hours }),
  setMyEmail: (address, mine) => call('set_my_email', { address, mine }),
  hideUnlinked: (documentId, personId) => call('hide_unlinked', { documentId, personId }),
  onSettingsChanged: (handler) => on<null>('settings-changed', () => handler()),
  exportAll: (folder, files, vcard) => call('export_all', { folder, files, vcard: vcard ?? null }),
  chooseExportDir: () => call('choose_export_dir'),
  saveDownload: (name, text) => call('save_download', { name, text }),
  createPerson: (data) => call('create_person', { data }),
  getPerson: (id) => call('get_person', { id }),
  updatePerson: (id, data, base) => call('update_person', { id, data, base: base ?? null }),
  listPeople: (query, company) => call('list_people', { query: query ?? null, company: company ?? null }),
  companies: () => call('companies'),
  departments: (company) => call('departments', { company: company ?? null }),
  personHistory: (id) => call('person_history', { id }),
  personDocuments: (id) => call('person_documents', { id }),
  documentPeople: (id) => call('document_people', { id }),
  trashPerson: (id) => call('trash_person', { id }),
  restorePerson: (id) => call('restore_person', { id }),
  listTrashedPeople: () => call('list_trashed_people'),
  purgePerson: (id) => call('purge_person', { id }),
  importPeople: (people) => call('import_people', { people }),
  quickNoteStatus: () => call('quick_note_status'),
  setQuickNoteShortcut: (shortcut) => call('set_quick_note_shortcut', { shortcut }),
  onQuickNote: (handler) => on<number>('quick-note', handler),
  quickTaskStatus: () => call('quick_task_status'),
  setQuickTaskShortcut: (shortcut) => call('set_quick_task_shortcut', { shortcut }),
  onQuickTask: (handler) => on<number>('quick-task', handler),
  backgroundStatus: () => call('background_status'),
  setRunInBackground: (enabled) => call('set_run_in_background', { enabled }),
  answerClose: (choice) => call('answer_close', { choice }),
  requestQuit: () => call('request_quit'),
  quitReady: (unsaved, texts, retrying, round) => call('quit_ready', { unsaved, texts, retrying, round }),
  quitQuestionShown: (ask) => call('quit_question_shown', { ask }),
  quitAnyway: () => call('quit_anyway'),
  cancelQuit: () => call('cancel_quit'),
  autostartStatus: () => call('autostart_status'),
  setAutostart: (enabled) => call('set_autostart', { enabled }),
  reminderSettings: () => call('reminder_settings'),
  setReminderSettings: (change) => call('set_reminder_settings', { enabled: change.enabled ?? null, allDayTime: change.allDayTime ?? null }),
  testNotification: () => call('test_notification'),
  onOpenTasks: (handler) => on('open-tasks', () => handler()),
  onBackgroundAsk: (handler) => on('background-ask', () => handler()),
  onWindowHidden: (handler) => on('window-hidden', () => handler()),
  onQuitRequested: (handler) => {
    // Erst angemeldete Fenster fragt das Backend. Läuft das Beenden da schon, ging das Ereignis womöglich vorbei.
    const listening = () => quitListening(([round, quitting]) => quitting && handler(round));
    listening();
    return on<number>('quit-requested', handler, listening);
  },
  onQuitQuestion: (handler) => on<QuitQuestion>('quit-question', (q) => handler(q.asker === getCurrentWindow().label ? q : null)),
  // Auch das Abbrechen kann vorbeigegangen sein.
  onQuitCancelled: (handler) => on<number>('quit-cancelled', handler, () => quitListening(([round]) => handler(round))),
  agentStatus: () => call('agent_status'),
  setAgentAccess: (enabled) => call('set_agent_access', { enabled }),
  setAgentAllowWrite: (allowed) => call('set_agent_allow_write', { allowed }),
  setAgentAllowPeople: (allowed) => call('set_agent_allow_people', { allowed }),
  setAgentAllowEdit: (allowed) => call('set_agent_allow_edit', { allowed }),
  documentOpened: (id) => call('document_opened', { id }),
  documentClosed: (id) => call('document_closed', { id }),
  setAgentPeopleDetails: (allowed) => call('set_agent_people_details', { allowed }),
  setAgentPermission: (name, allowed) => call('set_agent_permission', { name, allowed }),
  chooseAgentImportDir: () => call('choose_agent_import_dir'),
  clearAgentImportDir: () => call('clear_agent_import_dir'),
  renewAgentToken: () => call('renew_agent_token'),
  addToClaudeDesktop: () => call('add_to_claude_desktop'),
  setAgentPort: (port) => call('set_agent_port', { port }),
  // Mit der eigenen Kennung: Was dieses Fenster selbst ändert, meldet die App nur den anderen (`tell_others`).
  onDocumentsChanged: (handler) => on<string>('documents-changed', handler, undefined, { target: getCurrentWindow().label }),
  listCalendars: () => call('list_calendars'),
  addCalendar: (name, url) => call('add_calendar', { name, url }),
  renameCalendar: (id, name) => call('rename_calendar', { id, name }),
  removeCalendar: (id) => call('remove_calendar', { id }),
  refreshCalendars: () => call('refresh_calendars'),
  calendarEvents: (from, to) => call('calendar_events', { from, to }),
  linkEventNote: (calendarId, uid, instance, documentId) => call('link_event_note', { calendarId, uid, instance, documentId }),
  eventNoteSiblings: (id) => call('event_note_siblings', { id }),
  onCalendarChanged: (handler) => on<null>('calendar-changed', () => handler()),
  mailInboxInfo: () => call('mail_inbox_info'),
  saveMailInbox: (config, password, turnOff = [], wasEnabled) => call('mail_inbox_save', { input: { config, password, turnOff, wasEnabled } }),
  testMailInbox: (config, password) => call('mail_inbox_test', { input: { config, password } }),
  checkMailInbox: () => call('mail_inbox_check'),
  removeMailInbox: () => call('mail_inbox_remove'),
  onMailInboxChanged: (handler) => on<null>('mail-inbox-changed', () => handler()),
  onMailTurnedOff: (handler) => {
    // Das Ereignis ging womöglich vorbei, bevor dieses Fenster zuhörte: Es zählt, was das Backend sich gemerkt hat.
    const look = () => void call<boolean>('mail_inbox_turned_off').then((off) => off && handler(), () => {});
    return on<SyncNotice>('sync-notice', ({ kind }) => kind === 'mailTurnedOff' && look(), look);
  },
  agentLog: (limit) => call('agent_log', { limit }),
  clearAgentLog: () => call('clear_agent_log'),
  onAgentActivity: (handler) => on('agent-activity', () => handler()),
  discardIfEmpty: (id) => call('discard_if_empty', { id }),
  windowsSupported: true,
  openDocWindow: (id) => call('open_doc_window', { id }),
  focusDocWindow: (id) => call('focus_doc_window', { id }),
  docWindowOpen: (id) => call('doc_window_open', { id }),
  showInMain: (route) => call('show_in_main', { route }),
  onOpenInMain: (handler) => on('open-in-main', handler),
  onDocWindowOpened: (handler) => on('doc-window-opened', handler),
  setWindowTitle: (title) => call('set_window_title', { title }),
  addAttachment: async (file) =>
    call('add_attachment', new Uint8Array(await file.arrayBuffer()), {
      headers: { 'x-name': encodeURIComponent(file.name), 'x-mime': encodeURIComponent(file.type) },
    }),
  attachmentUrl: (url) => (url.startsWith('attachment:') ? convertFileSrc(url.slice('attachment:'.length), 'weile-file') : url),
  attachmentState: (hash) => call('attachment_state', { hash }),
  openAttachment: (hash) => call('open_attachment', { hash }),
  openProjectLink: (which) => call('open_project_link', { which }),
  language: () => call('get_language'),
  setLanguage: (choice) => call('set_language', { choice }),
  libraryGeneration,
  onLibraryReplaced: (handler) => {
    replaced.add(handler);
    return () => replaced.delete(handler);
  },
  libraryStatus: () => call('library_status'),
  moveLibrary: () => call('move_library'),
  openLibrary: (useDefault) => call('open_library', { default: useDefault }),
  confirmOpenLibrary: () => call('confirm_open_library'),
  deletePreviousLibrary: () => call('delete_previous_library'),
  revealLibrary: () => call('reveal_library'),
  backupStatus: () => call('backup_status'),
  backupNow: () => call('backup_now'),
  backupIsOtherLibrary: (fileName) => call('backup_is_other_library', { fileName }),
  restoreBackup: (fileName) => call('restore_backup', { fileName }),
  chooseBackupDir: () => call('choose_backup_dir'),
  resetBackupDir: () => call('reset_backup_dir'),
  chooseSecondBackupDir: () => call('choose_second_backup_dir'),
  resetSecondBackupDir: () => call('reset_second_backup_dir'),
  createLibraryFromBackup: () => call('create_library_from_backup'),
  clearBackupWarnings: () => call('clear_backup_warnings'),
  onBackupWarning: (handler) => on('backup-warning', () => handler()),
  syncStatus: () => call('sync_status'),
  syncEnable: () => call('sync_enable'),
  syncRetry: () => call('sync_retry'),
  syncNewKey: () => call('sync_new_key'),
  syncSetPaused: (paused) => call('sync_set_paused', { paused }),
  syncSetPort: (port) => call('sync_set_port', { port }),
  syncSetName: (name) => call('sync_set_name', { name }),
  syncAllowPairing: (on) => call('sync_allow_pairing', { on }),
  syncConnect: (target, mode, confirmed) => call('sync_connect', { target, mode, confirmed: confirmed ?? null }),
  syncAnswerPairing: (ok) => call('sync_answer_pairing', { ok }),
  syncCancelConnect: () => call('sync_cancel_connect'),
  syncRemovePeer: (deviceId) => call('sync_remove_peer', { deviceId }),
  syncLeave: () => call('sync_leave'),
  syncCheck: (deviceId) => call('sync_check', { deviceId }),
  syncResync: (deviceId) => call('sync_resync', { deviceId }),
  syncSaveDiagnostic: (deviceId) => call('sync_save_diagnostic', { deviceId }),
  onSyncChanged: (handler) => on<null>('sync-changed', () => handler()),
  onSyncPairing: (handler) => on('sync-pairing', handler),
  onSyncPairingEnded: (handler) => on('sync-pairing-ended', handler),
  onSyncJoinProgress: (handler) => on('sync-join-progress', handler),
  syncConflicts: (objectId) => call('sync_conflicts', { objectId: objectId ?? null }),
  syncResolveConflict: ({ conflict, seen }, uid) => call('sync_resolve_conflict', { conflict, seen, uid }),
  syncQuestions: () => call('sync_questions'),
  syncAnswerQuestion: ({ question, seen }, keep) => call('sync_answer_question', { question, seen, keep }),
  syncReplaced: (id) => call('sync_replaced', { id }),
  syncAdoptedFrom: (object, over) => call('sync_adopted_from', { object, over }),
  onSyncNotice: (handler) => on('sync-notice', handler),
  onAttachmentArrived: (handler) => on('attachment-arrived', handler),
};

/**
 * Webadressen öffnet der Browser. `window.open` ist der Weg, den der Editor für Links im Text geht; in der App täte es sonst
 * nichts, denn neue Fenster mit fremden Seiten gibt es hier nicht.
 */
export function openLinksInBrowser(): void {
  const open = window.open.bind(window);
  window.open = (url, ...rest) => {
    if (!/^https?:/i.test(String(url ?? ''))) return open(url, ...rest);
    tauriApi.openLink(String(url)).catch((e) => console.error('Link öffnen:', e));
    return null;
  };
}
