import { useSyncExternalStore } from 'react';
import type { DocumentMeta } from '../api/types';
import { formatDay, formatTime } from '../lib/time';

/** Anzeigename eines Dokuments: Titel, sonst Ankerzeit. */
export function documentLabel(m: Pick<DocumentMeta, 'title' | 'anchorAt'>): string {
  return m.title.trim() || `${formatDay(m.anchorAt)} · ${formatTime(m.anchorAt)}`;
}

/**
 * Kleiner globaler Speicher für Titel verlinkter Dokumente und die Navigation.
 * Bewusst außerhalb von React-Context, weil BlockNote Inline-Elemente in eigenen Wurzeln rendert.
 */
type Listener = () => void;
const labels = new Map<string, string | null>(); // null = gelöscht/unbekannt
const listeners = new Set<Listener>();
let version = 0;
let openHandler: (id: string) => void = () => {};
let loader: ((id: string) => Promise<DocumentMeta>) | null = null;

function emit() {
  version++;
  listeners.forEach((l) => l());
}

export const docLinkStore = {
  setLoader(fn: (id: string) => Promise<DocumentMeta>) {
    loader = fn;
  },
  setOpenHandler(fn: (id: string) => void) {
    openHandler = fn;
  },
  open(id: string) {
    openHandler(id);
  },
  remember(metas: DocumentMeta[]) {
    metas.forEach((m) => labels.set(m.id, m.deletedAt === null ? documentLabel(m) : null));
    emit();
  },
  label(id: string): string | null | undefined {
    if (!labels.has(id) && loader) {
      labels.set(id, undefined as unknown as null); // Mehrfachladen vermeiden
      loader(id)
        .then((m) => docLinkStore.remember([m]))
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

export function useDocLinkLabel(id: string): string | null | undefined {
  useSyncExternalStore(docLinkStore.subscribe, docLinkStore.snapshot);
  return docLinkStore.label(id);
}
