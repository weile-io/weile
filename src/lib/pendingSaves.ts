/**
 * Ausstehende Speichervorgänge (Editor mit Verzögerung, Titel), die vor dem Beenden oder
 * Verstecken des Fensters sofort geschrieben werden müssen.
 */
type Flusher = () => Promise<void> | void;

const flushers = new Set<Flusher>();

/** Meldet eine Speicherfunktion an; gibt die Abmeldung zurück. */
export function registerFlusher(f: Flusher): () => void {
  flushers.add(f);
  return () => {
    flushers.delete(f);
  };
}

const inflight = new Set<Promise<unknown>>();

/**
 * Meldet einen laufenden Speichervorgang an. Nötig, weil der Editor beim Verlassen eines Dokuments
 * speichert, während die nächste Ansicht schon lädt (z. B. die Aufgabenliste).
 */
export function trackSave<T>(p: Promise<T>): Promise<T> {
  inflight.add(p);
  notify();
  const done = () => {
    inflight.delete(p);
    notify();
  };
  p.then(done, done);
  return p;
}

/**
 * Wartet, bis die gerade laufenden Speichervorgänge durch sind (ohne neue anzustoßen). Erst nach
 * dem aktuellen Durchlauf, damit Speichern aus Aufräumfunktionen (Editor schließt) mitzählt.
 */
export async function whenSaved(): Promise<void> {
  await new Promise((r) => setTimeout(r, 0));
  await Promise.allSettled([...inflight]);
}

/** Alles Ausstehende speichern. Fehler melden die Komponenten selbst; hier wird nur gewartet. */
export async function flushAll(): Promise<void> {
  await Promise.allSettled([...flushers].map(async (f) => f()));
  await Promise.allSettled([...inflight]);
}

// ---------------------------------------------------------------- Speicherstatus für die Oberfläche

/** `saved`: nichts offen · `pending`: Änderung wartet aufs Speichern · `saving`: wird geschrieben · `failed`: Fehler. */
export type SaveState = 'saved' | 'pending' | 'saving' | 'failed';

const pending = new Set<string>();
const failed = new Set<string>();
const listeners = new Set<() => void>();
const notify = () => listeners.forEach((l) => l());

/** Eine Änderung (z. B. `doc:<id>`, `title:<id>`) wartet aufs Speichern. */
export function markPending(key: string): void {
  pending.add(key);
  failed.delete(key);
  notify();
}

/** Gespeichert: Markierung entfernen. */
export function markSaved(key: string): void {
  pending.delete(key);
  failed.delete(key);
  notify();
}

/** Speichern fehlgeschlagen: bleibt offen, bis es gelingt. */
export function markFailed(key: string): void {
  pending.add(key);
  failed.add(key);
  notify();
}

export function saveState(): SaveState {
  if (failed.size) return 'failed';
  if (inflight.size) return 'saving';
  if (pending.size) return 'pending';
  return 'saved';
}

export function subscribeSaveState(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}
