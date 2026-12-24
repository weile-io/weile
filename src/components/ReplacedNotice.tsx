import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react';
import type { ReplacedVersion, WeileApi } from '../api/types';
import { t } from '../i18n';
import { FloatingNotice } from './FloatingNotice';

/**
 * Wo es keine Wahl zwischen Fassungen gibt (`syncReplaced`): die Meldung, dass eine andere etwas ersetzt hat und wo es noch
 * steht. `look` sieht nach; beim ersten Mal nach dem Öffnen gilt, was da ist, als bekannt.
 */
export function useReplaced(api: WeileApi, id: string, openHistory: (blockId: string) => void): [ReactNode, () => void] {
  const [shown, setShown] = useState<ReplacedVersion | null>(null);
  const known = useRef<Set<string> | null>(null);
  // Der Reihe nach: Nur die erste Antwort ist der Stand beim Öffnen.
  const turn = useRef<Promise<void>>(Promise.resolve());
  const current = useRef<string | null>(null);
  useEffect(() => {
    current.current = id;
    return () => {
      current.current = null;
      known.current = null;
      turn.current = Promise.resolve();
      setShown(null);
    };
  }, [api, id]);
  const look = useCallback(() => {
    const mine: Promise<void> = turn.current
      .then(() => api.syncReplaced(id))
      .then(
        (all) => {
          if (current.current !== id) return;
          const key = (r: ReplacedVersion) => `${r.target} ${r.uid}`;
          const before = known.current;
          known.current = new Set(all.map(key));
          const fresh = before && all.filter((r) => !before.has(key(r))).at(-1);
          if (fresh) setShown(fresh);
        },
        () => {}, // beim nächsten Anlass wieder
      );
    turn.current = mine;
  }, [api, id]);
  if (!shown) return [null, look];
  const { target, title } = shown;
  const text =
    title === null
      ? t('Hier wurde in zwei Fenstern zugleich geschrieben, und ein Text hat den anderen ersetzt. Der ersetzte steht im Verlauf des Blocks.')
      : t('Der Titel wurde in zwei Fenstern zugleich geändert. Ersetzt wurde „{title}“.', { title });
  const notice = (
    <FloatingNotice text={text}>
      {title === null && (
        <button
          type="button"
          className="wl-btn"
          onClick={() => {
            setShown(null);
            openHistory(target);
          }}
        >
          {t('Verlauf ansehen')}
        </button>
      )}
      <button type="button" className="wl-btn wl-btn--quiet" aria-label={t('Hinweis schließen')} onClick={() => setShown(null)}>
        ×
      </button>
    </FloatingNotice>
  );
  return [notice, look];
}
