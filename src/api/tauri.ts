import { invoke } from '@tauri-apps/api/core';
import type { ContextApi } from './types';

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
  near: (id, windowMs) => invoke('near', { id, windowMs }),
  parallel: (id) => invoke('parallel', { id }),
  backlinks: (id) => invoke('backlinks', { id }),
  search: (query) => invoke('search', { query }),
  suggestDocuments: (query, around, exclude) =>
    invoke('suggest_documents', { query, around, exclude: exclude ?? null }),
  allTags: () => invoke('all_tags'),
  trash: (id) => invoke('trash', { id }),
  restore: (id) => invoke('restore', { id }),
  listTrash: () => invoke('list_trash'),
  purge: (id) => invoke('purge', { id }),
  emptyTrash: () => invoke('empty_trash'),
  getSetting: (key) => invoke('get_setting', { key }),
  setSetting: (key, value) => invoke('set_setting', { key, value }),
  exportAll: (folder, files) => invoke('export_all', { folder, files }),
};
