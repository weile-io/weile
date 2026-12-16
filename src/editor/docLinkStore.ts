import { t } from '../i18n';
import type { DocumentMeta, Person } from '../api/types';
import { formatDay, formatTime } from '../lib/time';
import { createLabelStore, useLabel } from './labelStore';

/** Anzeigename eines Dokuments: Titel, sonst Ankerzeit. */
export function documentLabel(m: Pick<DocumentMeta, 'title' | 'anchorAt'> & { kind?: DocumentMeta['kind'] }): string {
  return m.title.trim() || (m.kind === 'topic' ? t('Thema ohne Namen') : documentWhen(m));
}

/** Zeitpunkt einer Notiz („Mo., 7. Dez. · 14:00“) bzw. „Thema“ – Themen haben keinen. */
export function documentWhen(m: Pick<DocumentMeta, 'anchorAt'> & { kind?: DocumentMeta['kind'] }): string {
  return m.kind === 'topic' ? t('Thema') : `${formatDay(m.anchorAt)} · ${formatTime(m.anchorAt)}`;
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
