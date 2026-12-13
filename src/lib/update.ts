import type { ContextApi, UpdateProgress } from '../api/types';
import { flushAll } from './pendingSaves';

/** Speichert alles Offene, dann lädt und installiert das Update; die App startet danach neu. */
export async function installUpdate(api: ContextApi): Promise<void> {
  await flushAll();
  await api.installUpdate();
}

/** „Update wird geladen … 42 %“ bzw. in MB, wenn die Größe unbekannt ist. */
export function progressText({ downloaded, total }: UpdateProgress): string {
  if (total && total > 0) {
    return `Update wird geladen … ${Math.min(100, Math.floor((downloaded * 100) / total))} %`;
  }
  return `Update wird geladen … ${(downloaded / 1_000_000).toFixed(1).replace('.', ',')} MB`;
}
