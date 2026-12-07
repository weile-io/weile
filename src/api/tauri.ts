import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type { ContextApi } from './types';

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
export const tauriApi: ContextApi = {
  createDocument: (tz, anchorAt) => invoke('create_document', { tz, anchorAt: anchorAt ?? null }),
  getDocument: (id) => invoke('get_document', { id }),
  saveDocument: (id, blocks) => invoke('save_document', { id, blocks }),
  setTitle: (id, title) => invoke('set_title', { id, title }),
  setAnchor: (id, anchorAt, tz) => invoke('set_anchor', { id, anchorAt, tz }),
  listDocuments: (opts = {}) =>
    invoke('list_documents', { from: opts.from ?? null, to: opts.to ?? null, tag: opts.tag ?? null }),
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
  trash: (id) => invoke('trash', { id }),
  restore: (id) => invoke('restore', { id }),
  listTrash: () => invoke('list_trash'),
  purge: (id) => invoke('purge', { id }),
  emptyTrash: () => invoke('empty_trash'),
  getSetting: (key) => invoke('get_setting', { key }),
  setSetting: (key, value) => invoke('set_setting', { key, value }),
  exportAll: (folder, files) => invoke('export_all', { folder, files }),
  chooseExportDir: () => invoke('choose_export_dir'),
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
};
