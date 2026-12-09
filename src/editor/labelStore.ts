import { useSyncExternalStore } from 'react';

/**
 * Kleiner globaler Speicher für Anzeigenamen verlinkter Einträge (Dokumente, Personen) und die
 * Navigation dorthin. Bewusst außerhalb von React-Context, weil BlockNote Inline-Elemente in
 * eigenen Wurzeln rendert.
 *
 * `label(id)`: `undefined` = wird geladen, `null` = gelöscht/unbekannt, sonst der Name.
 */
export function createLabelStore<T extends { id: string }>(labelOf: (item: T) => string | null) {
  type Listener = () => void;
  const labels = new Map<string, string | null>();
  const listeners = new Set<Listener>();
  let version = 0;
  let openHandler: (id: string) => void = () => {};
  let loader: ((id: string) => Promise<T>) | null = null;

  const emit = () => {
    version++;
    listeners.forEach((l) => l());
  };

  const store = {
    setLoader(fn: (id: string) => Promise<T>) {
      loader = fn;
    },
    setOpenHandler(fn: (id: string) => void) {
      openHandler = fn;
    },
    open(id: string) {
      openHandler(id);
    },
    remember(items: T[]) {
      items.forEach((m) => labels.set(m.id, labelOf(m)));
      emit();
    },
    label(id: string): string | null | undefined {
      if (!labels.has(id) && loader) {
        labels.set(id, undefined as unknown as null); // Mehrfachladen vermeiden
        loader(id)
          .then((m) => store.remember([m]))
          .catch(() => {
            labels.set(id, null);
            emit();
          });
      }
      return labels.get(id);
    },
    subscribe(l: Listener) {
      listeners.add(l);
      return () => listeners.delete(l);
    },
    snapshot: () => version,
  };
  return store;
}

export type LabelStore = ReturnType<typeof createLabelStore>;

/** Name eines Eintrags; aktualisiert sich, wenn der Speicher Neues erfährt. */
export function useLabel(store: Pick<LabelStore, 'subscribe' | 'snapshot' | 'label'>, id: string): string | null | undefined {
  useSyncExternalStore(store.subscribe, store.snapshot);
  return store.label(id);
}
