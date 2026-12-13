import { useSyncExternalStore } from 'react';

/**
 * Gemeinsamer Minutentakt: Komponenten, die eine Zeit relativ zu „jetzt“ anzeigen (Fälligkeit
 * überfällig/heute), rendern damit jede Minute neu – auch wenn die App über Mitternacht offen
 * bleibt. Der Takt läuft nur, solange ihn jemand nutzt.
 */
export const TICK_MS = 60_000;

const listeners = new Set<() => void>();
let timer: ReturnType<typeof setInterval> | null = null;
let tick = 0;

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  if (!timer)
    timer = setInterval(() => {
      tick++;
      listeners.forEach((l) => l());
    }, TICK_MS);
  return () => {
    listeners.delete(listener);
    if (listeners.size === 0 && timer) {
      clearInterval(timer);
      timer = null;
    }
  };
}

/** Rendert die aufrufende Komponente einmal pro Minute neu; gibt die Zahl der Takte zurück. */
export function useMinuteTick(): number {
  return useSyncExternalStore(subscribe, () => tick);
}
