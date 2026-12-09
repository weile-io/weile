import type { DocumentMeta, Person } from '../api/types';
import { formatDay, formatTime } from '../lib/time';
import { createLabelStore, useLabel } from './labelStore';

/** Anzeigename eines Dokuments: Titel, sonst Ankerzeit. */
export function documentLabel(m: Pick<DocumentMeta, 'title' | 'anchorAt'>): string {
  return m.title.trim() || `${formatDay(m.anchorAt)} · ${formatTime(m.anchorAt)}`;
}

/** Titel verlinkter Dokumente (`docLink`) und Navigation dorthin. */
export const docLinkStore = createLabelStore<DocumentMeta>((m) => (m.deletedAt === null ? documentLabel(m) : null));

export function useDocLinkLabel(id: string): string | null | undefined {
  return useLabel(docLinkStore, id);
}

/** Namen erwähnter Personen (`personMention`) und Navigation zur Personenseite. */
export const personStore = createLabelStore<Person>((p) => (p.deletedAt === null ? p.displayName : null));

export function usePersonLabel(id: string): string | null | undefined {
  return useLabel(personStore, id);
}
