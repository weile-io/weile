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
  const done = () => inflight.delete(p);
  p.then(done, done);
  return p;
}

/** Alles Ausstehende speichern. Fehler melden die Komponenten selbst; hier wird nur gewartet. */
export async function flushAll(): Promise<void> {
  await Promise.allSettled([...flushers].map(async (f) => f()));
  await Promise.allSettled([...inflight]);
}
