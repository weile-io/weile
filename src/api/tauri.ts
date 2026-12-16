import { convertFileSrc, invoke } from '@tauri-apps/api/core';
import { emit, listen } from '@tauri-apps/api/event';
import type { WeileApi } from './types';

/** listen() meldet sich asynchron an; wer vorher abmeldet, wird danach sofort wieder abgemeldet. */
function on<T>(event: string, handler: (payload: T) => void): () => void {
  let unlisten: (() => void) | null = null;
  let gone = false;
  void listen<T>(event, (e) => handler(e.payload)).then((u) => {
    if (gone) u();
    else unlisten = u;
  });
  return () => {
    gone = true;
    unlisten?.();
  };
}

/** Echte Umsetzung: ruft die Commands in src-tauri/src/lib.rs auf. */
export const tauriApi: WeileApi = {
  createDocument: (tz, anchorAt) => invoke('create_document', { tz, anchorAt: anchorAt ?? null }),
  getDocument: (id) => invoke('get_document', { id }),
  saveDocument: (id, blocks) => invoke('save_document', { id, blocks }),
  setTitle: (id, title) => invoke('set_title', { id, title }),
  setAnchor: (id, anchorAt, tz) => invoke('set_anchor', { id, anchorAt, tz }),
  listDocuments: (opts = {}) =>
    invoke('list_documents', { from: opts.from ?? null, to: opts.to ?? null, tag: opts.tag ?? null }),
  createTopic: (tz, title) => invoke('create_topic', { tz, title }),
  setKind: (id, kind) => invoke('set_kind', { id, kind }),
  listTopics: () => invoke('list_topics'),
  history: (id) => invoke('history', { id }),
  documentAt: (id, at) => invoke('document_at', { id, at }),
  restoreVersion: (id, at) => invoke('restore_version', { id, at }),
  blockHistory: (id, blockId) => invoke('block_history', { id, blockId }),
  restoreBlock: (id, versionId) => invoke('restore_block', { id, versionId }),
  near: (id, windowMs) => invoke('near', { id, windowMs }),
  parallel: (id) => invoke('parallel', { id }),
  backlinks: (id) => invoke('backlinks', { id }),
  search: (query) => invoke('search', { query }),
  suggestDocuments: (query, around, exclude) =>
    invoke('suggest_documents', { query, around, exclude: exclude ?? null }),
  allTags: () => invoke('all_tags'),
  listTasks: (includeDone) => invoke('list_tasks', { includeDone }),
  setTaskChecked: (documentId, blockId, checked) => invoke('set_task_checked', { documentId, blockId, checked }),
  setTaskDue: (documentId, blockId, due) => invoke('set_task_due', { documentId, blockId, due }),
  setTaskStatus: (documentId, blockId, status) => invoke('set_task_status', { documentId, blockId, status }),
  listArchivedTasks: () => invoke('list_archived_tasks'),
  archiveClosedTasks: () => invoke('archive_closed_tasks'),
  trash: (id) => invoke('trash', { id }),
  restore: (id) => invoke('restore', { id }),
  listTrash: () => invoke('list_trash'),
  purge: (id) => invoke('purge', { id }),
  emptyTrash: () => invoke('empty_trash'),
  getSetting: (key) => invoke('get_setting', { key }),
  setSetting: (key, value) => invoke('set_setting', { key, value }),
  exportAll: (folder, files, vcard) => invoke('export_all', { folder, files, vcard: vcard ?? null }),
  chooseExportDir: () => invoke('choose_export_dir'),
  saveDownload: (name, text) => invoke('save_download', { name, text }),
  createPerson: (data) => invoke('create_person', { data }),
  getPerson: (id) => invoke('get_person', { id }),
  updatePerson: (id, data) => invoke('update_person', { id, data }),
  listPeople: (query, company) => invoke('list_people', { query: query ?? null, company: company ?? null }),
  companies: () => invoke('companies'),
  departments: (company) => invoke('departments', { company: company ?? null }),
  personHistory: (id) => invoke('person_history', { id }),
  personDocuments: (id) => invoke('person_documents', { id }),
  documentPeople: (id) => invoke('document_people', { id }),
  trashPerson: (id) => invoke('trash_person', { id }),
  restorePerson: (id) => invoke('restore_person', { id }),
  listTrashedPeople: () => invoke('list_trashed_people'),
  purgePerson: (id) => invoke('purge_person', { id }),
  importPeople: (people) => invoke('import_people', { people }),
  quickNoteStatus: () => invoke('quick_note_status'),
  setQuickNoteShortcut: (shortcut) => invoke('set_quick_note_shortcut', { shortcut }),
  onQuickNote: (handler) => on<number>('quick-note', handler),
  backgroundStatus: () => invoke('background_status'),
  setRunInBackground: (enabled) => invoke('set_run_in_background', { enabled }),
  answerClose: (choice) => invoke('answer_close', { choice }),
  requestQuit: () => invoke('request_quit'),
  quitApp: () => invoke('quit_app'),
  autostartStatus: () => invoke('autostart_status'),
  setAutostart: (enabled) => invoke('set_autostart', { enabled }),
  reminderSettings: () => invoke('reminder_settings'),
  setReminderSettings: (settings) => invoke('set_reminder_settings', { settings }),
  testNotification: () => invoke('test_notification'),
  onOpenTasks: (handler) => on('open-tasks', () => handler()),
  onBackgroundAsk: (handler) => on('background-ask', () => handler()),
  onWindowHidden: (handler) => on('window-hidden', () => handler()),
  onQuitRequested: (handler) => on('quit-requested', () => handler()),
  agentStatus: () => invoke('agent_status'),
  setAgentAccess: (enabled) => invoke('set_agent_access', { enabled }),
  setAgentAllowWrite: (allowed) => invoke('set_agent_allow_write', { allowed }),
  setAgentPeopleDetails: (allowed) => invoke('set_agent_people_details', { allowed }),
  renewAgentToken: () => invoke('renew_agent_token'),
  setAgentPort: (port) => invoke('set_agent_port', { port }),
  onDocumentsChanged: (handler) => on<string>('documents-changed', handler),
  discardIfEmpty: (id) => invoke('discard_if_empty', { id }),
  windowsSupported: true,
  openDocWindow: (id) => invoke('open_doc_window', { id }),
  focusDocWindow: (id) => invoke('focus_doc_window', { id }),
  showInMain: (route) => invoke('show_in_main', { route }),
  onOpenInMain: (handler) => on('open-in-main', handler),
  setWindowTitle: (title) => invoke('set_window_title', { title }),
  notifyDocumentsChanged: (id) => emit('documents-changed', id),
  addAttachment: async (file) =>
    invoke('add_attachment', new Uint8Array(await file.arrayBuffer()), {
      headers: { 'x-name': encodeURIComponent(file.name), 'x-mime': encodeURIComponent(file.type) },
    }),
  attachmentUrl: (url) => (url.startsWith('attachment:') ? convertFileSrc(url.slice('attachment:'.length), 'weile-file') : url),
  openAttachment: (hash) => invoke('open_attachment', { hash }),
  openProjectLink: (which) => invoke('open_project_link', { which }),
  language: () => invoke('get_language'),
  setLanguage: (choice) => invoke('set_language', { choice }),
  libraryStatus: () => invoke('library_status'),
  moveLibrary: () => invoke('move_library'),
  openLibrary: (useDefault) => invoke('open_library', { default: useDefault }),
  confirmOpenLibrary: () => invoke('confirm_open_library'),
  deletePreviousLibrary: () => invoke('delete_previous_library'),
  revealLibrary: () => invoke('reveal_library'),
  backupStatus: () => invoke('backup_status'),
  backupNow: () => invoke('backup_now'),
  restoreBackup: (fileName) => invoke('restore_backup', { fileName }),
  chooseBackupDir: () => invoke('choose_backup_dir'),
  resetBackupDir: () => invoke('reset_backup_dir'),
  clearBackupWarnings: () => invoke('clear_backup_warnings'),
  onBackupWarning: (handler) => on('backup-warning', () => handler()),
};
