import { useSyncExternalStore } from 'react';
import type { WeileApi } from '../api/types';
import { flushAll, saveState, unsavedTexts } from './pendingSaves';

/** So lange kommt der Text einer Eingabemethode noch an, nachdem sie abgeschlossen wurde. */
const COMPOSED_MS = 100;

let quitting = false;
let composing = false;
const listeners = new Set<() => void>();
const setQuitting = (on: boolean) => {
  quitting = on;
  listeners.forEach((l) => l());
};

/** Das Beenden läuft: Dieses Fenster nimmt keine Eingabe mehr an (`Quitting`). */
export const useQuitting = () =>
  useSyncExternalStore(
    (l) => {
      listeners.add(l);
      return () => listeners.delete(l);
    },
    () => quitting,
  );

const block = (e: Event) => {
  e.preventDefault();
  e.stopImmediatePropagation();
};
const INPUT = ['beforeinput', 'paste', 'cut', 'drop'];

/**
 * Beenden: Von da an nimmt das Fenster keine Eingabe mehr an, speichert und meldet dann, ob Text übrig blieb. Was daraus
 * folgt, steht an einer Stelle, in src-tauri/src/background.rs (`finish_quit`).
 */
export function answerQuit(api: Pick<WeileApi, 'onQuitRequested' | 'quitReady'>): () => void {
  const compose = (e: Event) => void (composing = e.type === 'compositionstart');
  window.addEventListener('compositionstart', compose, true);
  window.addEventListener('compositionend', compose, true);
  const answer = async () => {
    const open = composing;
    // Ohne Fokus schließt der Browser die Eingabemethode ab; was sie noch schreibt, gehört dazu.
    if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
    setQuitting(true);
    window.addEventListener('keydown', block, true);
    if (open) await new Promise((r) => setTimeout(r, COMPOSED_MS));
    INPUT.forEach((type) => window.addEventListener(type, block, true));
    await flushAll();
    await api.quitReady(saveState() !== 'saved' || unsavedTexts().length > 0);
  };
  const off = api.onQuitRequested(() => {
    if (!quitting) void answer().catch((e) => console.error('Beenden:', e));
  });
  return () => {
    off();
    window.removeEventListener('compositionstart', compose, true);
    window.removeEventListener('compositionend', compose, true);
    ['keydown', ...INPUT].forEach((type) => window.removeEventListener(type, block, true));
    composing = false;
    setQuitting(false);
  };
}

/** Strg/⌘ + Q, ohne Umschalt und Alt (Strg+Alt+Q ist auf deutschen Tastaturen das @). */
export const isQuitKey = (e: KeyboardEvent): boolean =>
  (e.metaKey || e.ctrlKey) && !e.altKey && !e.shiftKey && e.key.toLowerCase() === 'q';
