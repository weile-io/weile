// Meldung im Hauptfenster: Notizen und Personen, die ein anderes Gerät aus dem Papierkorb geholt hat.
import { useCallback, useEffect, useState } from 'react';
import type { SyncNotice, SyncObject, WeileApi } from '../api/types';
import { t } from '../i18n';
import { isTrashed, NOT_FOUND, objectTitle } from '../lib/questions';

type Restored = SyncNotice & { object: SyncObject };

const same = (a: SyncObject, b: SyncObject) => a.kind === b.kind && a.id === b.id;

/** Neben anderen steht von einem langen Titel nur der Anfang, geschnitten zwischen ganzen Zeichen (Emoji). */
function shorten(title: string): string {
  const chars = Array.from(new Intl.Segmenter().segment(title), (x) => x.segment);
  return chars.length > 40 ? `${chars.slice(0, 39).join('').trimEnd()}…` : title;
}

/** „Geändert oder wiederhergestellt“: Was von beidem es war, sagt der Abgleich nicht. */
function restoredText(list: Restored[]): string {
  const [{ title, object, device }] = list;
  const cause = list.every((x) => x.device !== null);
  if (list.length === 1) {
    const it = { title: objectTitle(title, object.kind) };
    return cause
      ? t('„{title}“ ist aus dem Papierkorb zurück: auf {device} geändert oder wiederhergestellt.', { ...it, device: device! })
      : t('„{title}“ ist aus dem Papierkorb zurück.', it);
  }
  const names = list.map((x) => shorten(objectTitle(x.title, x.object.kind)));
  const [a, b, c] = names;
  // Ab vier sind es immer mehrere „weitere“: Das passt für Notizen und Personen.
  const who =
    names.length === 2 ? t('„{a}“ und „{b}“', { a, b }) : names.length === 3 ? t('„{a}“, „{b}“ und „{c}“', { a, b, c }) : t('„{a}“, „{b}“ und {n} weitere', { a, b, n: names.length - 2 });
  return cause
    ? t('{who} sind aus dem Papierkorb zurück: auf einem anderen Gerät geändert oder wiederhergestellt.', { who })
    : t('{who} sind aus dem Papierkorb zurück.', { who });
}

/** Was seit dem letzten Wegklicken zurückkam, in einer Meldung. */
export function useRestored(api: WeileApi, onOpen: (o: SyncObject) => void, onError: (message: string) => void) {
  const [list, setList] = useState<Restored[]>([]);
  /** Statt „Öffnen“: Sie ist schon wieder weg. */
  const [gone, setGone] = useState<string | null>(null);
  useEffect(
    () =>
      api.onSyncNotice((n) => {
        const { kind, object } = n;
        if (kind !== 'restoredFromTrash' || !object) return;
        setGone(null);
        setList((l) => [...l.filter((x) => !same(x.object, object)), { ...n, object }]);
      }),
    [api],
  );
  const drop = useCallback((o: SyncObject) => setList((l) => l.filter((x) => !same(x.object, o))), []);
  const open = async ({ object, title }: Restored) => {
    const away = (text: string) => {
      drop(object);
      setGone(text);
    };
    const it = { title: objectTitle(title, object.kind) };
    let trashed: boolean;
    try {
      trashed = await isTrashed(api, object);
    } catch (e) {
      if (!NOT_FOUND.test(String(e))) return onError(t('Dokument konnte nicht geladen werden: {e}', { e: String(e) }));
      return away(t('„{title}“ wurde inzwischen endgültig gelöscht.', it));
    }
    if (trashed) return away(t('„{title}“ liegt inzwischen wieder im Papierkorb.', it));
    drop(object);
    onOpen(object);
  };
  return {
    text: gone ?? (list.length ? restoredText(list) : null),
    /** Nur bei einer; mehrere stehen wieder, wo sie waren. */
    open: list.length === 1 && gone === null ? () => void open(list[0]) : null,
    /** Was inzwischen noch zurückkam, steht danach da. */
    close: () => (gone === null ? setList([]) : setGone(null)),
    /** Hier wieder in den Papierkorb gelegt. */
    drop,
  };
}
