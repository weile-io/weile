import { useSyncExternalStore } from 'react';
import { NOT_FOUND } from '../lib/questions';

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
  // Vielleicht überholt: Bis der neue Name da ist, gilt der alte. Geladen wird nur, was noch jemand zeigt.
  const stale = new Set<string>();
  // Je Eintrag läuft höchstens ein Ladevorgang. `outdated`: Seither hat sich der Name vielleicht wieder geändert, dann zählt
  // die Antwort nicht, und es wird danach noch einmal geladen.
  const loading = new Map<string, { outdated: boolean }>();
  const listeners = new Set<Listener>();
  let version = 0;
  let openHandler: (id: string) => void = () => {};
  let loader: ((id: string) => Promise<T>) | null = null;

  const emit = () => {
    version++;
    listeners.forEach((l) => l());
  };
  const put = (id: string, label: string | null) => {
    stale.delete(id);
    loading.delete(id);
    const same = labels.has(id) && labels.get(id) === label;
    labels.set(id, label);
    return !same;
  };
  const load = (id: string) => {
    const known = labels.has(id);
    const turn = { outdated: false };
    stale.delete(id);
    loading.set(id, turn);
    const done = (answer: () => boolean) => {
      if (loading.get(id) !== turn) return;
      if (!turn.outdated) return void (answer() && emit());
      loading.delete(id);
      stale.add(id);
      emit(); // wer ihn noch zeigt, fragt wieder danach
    };
    loader!(id).then(
      (m) => done(() => put(id, labelOf(m))),
      (e) =>
        done(() => {
          if (!known || NOT_FOUND.test(String(e))) return put(id, null);
          loading.delete(id); // ein bekannter Name bleibt stehen, wenn nur das Nachladen scheiterte
          return false;
        }),
    );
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
      if (items.map((m) => put(m.id, labelOf(m))).includes(true)) emit();
    },
    /** Der Name (ohne `id`: jeder) hat sich vielleicht geändert. */
    outdate(id?: string) {
      const ids = (id === undefined ? [...labels.keys(), ...loading.keys()] : [id]).filter((x) => labels.has(x) || loading.has(x));
      if (!ids.length) return;
      ids.forEach((x) => stale.add(x));
      emit(); // wer einen davon zeigt, fragt wieder danach
    },
    label(id: string): string | null | undefined {
      const running = loading.get(id);
      if (running) {
        if (stale.delete(id)) running.outdated = true;
      } else if (loader && (stale.has(id) || !labels.has(id))) load(id);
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
