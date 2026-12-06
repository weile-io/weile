import { createMemoryApi } from './memory';
import { seedDemo } from './demo';
import { tauriApi } from './tauri';
import type { ContextApi } from './types';

/** In Tauri die echte API; im normalen Browser (npm run dev) eine In-Memory-API mit Beispieldaten. */
export async function createApi(): Promise<ContextApi> {
  if ('__TAURI_INTERNALS__' in window) return tauriApi;
  const api = createMemoryApi();
  await seedDemo(api, Date.now());
  return api;
}
