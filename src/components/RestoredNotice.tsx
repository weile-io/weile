// Meldung im Hauptfenster: Notizen und Personen, die ein anderes Gerät aus dem Papierkorb geholt hat.
import { useCallback, useEffect, useState } from 'react';
import type { SyncNotice, SyncObject, WeileApi } from '../api/types';
import { t } from '../i18n';
import { isTrashed, NOT_FOUND, objectTitle } from '../lib/questions';

const same = (a: SyncObject, b: SyncObject) => a.kind === b.kind && a.id === b.id;

/** „Geändert oder wiederhergestellt“: Was von beidem es war, sagt der Abgleich nicht. */
function restoredText(list: SyncNotice[]): string {
  const [{ title, object, device }] = list;
  const cause = list.every((x) => x.device !== null);
  if (list.length === 1) {
    const it = { title: objectTitle(title, object.kind) };
    return cause
      ? t('„{title}“ ist aus dem Papierkorb zurück: auf {device} geändert oder wiederhergestellt.', { ...it, device: device! })
      : t('„{title}“ ist aus dem Papierkorb zurück.', it);
  }
  return cause
    ? t('{n} Notizen oder Personen sind aus dem Papierkorb zurück: auf einem anderen Gerät geändert oder wiederhergestellt.', { n: list.length })
    : t('{n} Notizen oder Personen sind aus dem Papierkorb zurück.', { n: list.length });
}

/** Was seit dem letzten Wegklicken zurückkam, in einer Meldung. */
export function useRestored(api: WeileApi, onOpen: (o: SyncObject) => void, onError: (message: string) => void) {
  const [list, setList] = useState<SyncNotice[]>([]);
  /** Statt „Öffnen“: Sie ist schon wieder weg. */
  const [gone, setGone] = useState<string | null>(null);
  useEffect(
    () =>
      api.onSyncNotice((n) => {
        if (n.kind !== 'restoredFromTrash') return;
        setGone(null);
        setList((l) => [...l.filter((x) => !same(x.object, n.object)), n]);
      }),
    [api],
  );
  const open = async ({ object, title }: SyncNotice) => {
    const it = { title: objectTitle(title, object.kind) };
    let trashed: boolean;
    try {
      trashed = await isTrashed(api, object);
    } catch (e) {
      if (!NOT_FOUND.test(String(e))) return onError(t('Dokument konnte nicht geladen werden: {e}', { e: String(e) }));
      return setGone(t('„{title}“ wurde inzwischen endgültig gelöscht.', it));
    }
    if (trashed) return setGone(t('„{title}“ liegt inzwischen wieder im Papierkorb.', it));
    setList([]);
    onOpen(object);
  };
  return {
    text: gone ?? (list.length ? restoredText(list) : null),
    /** Nur bei einer; mehrere stehen wieder, wo sie waren. */
    open: list.length === 1 && gone === null ? () => void open(list[0]) : null,
    close: () => {
      setList([]);
      setGone(null);
    },
    /** Hier wieder in den Papierkorb gelegt. */
    drop: useCallback((o: SyncObject) => setList((l) => l.filter((x) => !same(x.object, o))), []),
  };
}
