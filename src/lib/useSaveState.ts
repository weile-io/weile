import { useSyncExternalStore } from 'react';
import { saveState, subscribeSaveState, type SaveState } from './pendingSaves';

/** Aktueller Speicherstatus aller offenen Notizen (Editor und Titel). */
export function useSaveState(): SaveState {
  return useSyncExternalStore(subscribeSaveState, saveState, saveState);
}
