import { createMemoryApi } from './memory';
import { seedDemo, seedDemoCalendar } from './demo';
import { tauriApi } from './tauri';
import type { WeileApi } from './types';

/** In Tauri die echte API; im normalen Browser (npm run dev) eine In-Memory-API mit Beispieldaten. */
export async function createApi(): Promise<WeileApi> {
  if ('__TAURI_INTERNALS__' in window) return tauriApi;
  let fake: number | null = null; // während des Befüllens: simulierte Uhrzeit
  const api = createMemoryApi(() => fake ?? Date.now());
  await seedDemo(api, Date.now(), (t) => (fake = t));
  seedDemoCalendar(api, Date.now());
  // Nur in der Entwicklungs-Vorschau: e2e-Tests spielen damit ein zweites Fenster nach, das
  // dasselbe Dokument ändert (z. B. eine Aufgabe abhakt), während es hier offen ist.
  if (import.meta.env.DEV) (window as unknown as { __weileApi?: WeileApi }).__weileApi = api;
  return api;
}
