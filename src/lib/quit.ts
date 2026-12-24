import type { WeileApi } from '../api/types';
import { flushAll, saveState, unsavedTexts } from './pendingSaves';

/**
 * Beenden: Jedes Fenster speichert und meldet dann, ob Text übrig blieb. Was daraus folgt, steht an einer Stelle,
 * in src-tauri/src/background.rs (`finish_quit`).
 */
export function answerQuit(api: Pick<WeileApi, 'onQuitRequested' | 'quitReady'>): () => void {
  return api.onQuitRequested(() => {
    void flushAll()
      .then(() => api.quitReady(saveState() === 'failed' || unsavedTexts().length > 0))
      .catch((e) => console.error('Beenden:', e));
  });
}

/** Strg/⌘ + Q, ohne Umschalt und Alt (Strg+Alt+Q ist auf deutschen Tastaturen das @). */
export const isQuitKey = (e: KeyboardEvent): boolean =>
  (e.metaKey || e.ctrlKey) && !e.altKey && !e.shiftKey && e.key.toLowerCase() === 'q';
