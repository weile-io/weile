import { createMemoryApi } from './memory';
import { seedDemo } from './demo';
import { tauriApi } from './tauri';
import type { ContextApi } from './types';

/** In Tauri die echte API; im normalen Browser (npm run dev) eine In-Memory-API mit Beispieldaten. */
export async function createApi(): Promise<ContextApi> {
  if ('__TAURI_INTERNALS__' in window) return tauriApi;
  let fake: number | null = null; // während des Befüllens: simulierte Uhrzeit
  const api = createMemoryApi(() => fake ?? Date.now());
  await seedDemo(api, Date.now(), (t) => (fake = t));
  return api;
}
