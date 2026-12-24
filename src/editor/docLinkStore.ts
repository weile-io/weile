import { t } from '../i18n';
import type { DocumentMeta, Person, WeileApi } from '../api/types';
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

/**
 * Hält beide aktuell, auch wenn ein anderes Gerät, ein anderes Fenster oder ein KI-Agent etwas umbenennt, löscht oder
 * zurückholt. Für Personen gibt es kein eigenes Ereignis: Ohne ID heißt es „alles neu laden“. Was das Hauptfenster ändert,
 * erfährt ein Notizfenster erst, wenn es wieder nach vorn kommt.
 */
export function watchLabels(api: Pick<WeileApi, 'onDocumentsChanged'>): () => void {
  const all = () => {
    docLinkStore.outdate();
    personStore.outdate();
  };
  const off = api.onDocumentsChanged((id) => (id ? docLinkStore.outdate(id) : all()));
  window.addEventListener('focus', all);
  return () => {
    off();
    window.removeEventListener('focus', all);
  };
}
