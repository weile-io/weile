import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react';
import type { AdoptedOver, SyncObject, WeileApi } from '../api/types';
import { t } from '../i18n';

/** So lange steht der Hinweis, dass das Offene anderswo geändert wurde. */
export const FOREIGN_HINT_MS = 6000;

/**
 * Der Hinweis (sonst `null`) und wie man ihn zeigt: mit den Marken von vor der Übernahme (`syncAdoptedFrom`). Er rückt den
 * Inhalt nicht.
 */
export function useForeignHint(api: WeileApi, kind: SyncObject['kind'], id: string): [ReactNode, (over: AdoptedOver) => void] {
  // `from: null`: ein anderes Fenster dieses Geräts.
  const [shown, setShown] = useState<{ from: string | null } | null>(null);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  // Es gilt die letzte Frage; nach dem Wechsel zu etwas anderem keine.
  const asked = useRef(0);
  const show = useCallback(
    (over: AdoptedOver) => {
      const turn = ++asked.current;
      const put = (from: string | null) => {
        if (asked.current !== turn) return;
        if (timer.current) clearTimeout(timer.current);
        timer.current = setTimeout(() => setShown(null), FOREIGN_HINT_MS);
        setShown({ from });
      };
      api.syncAdoptedFrom({ kind, id }, over).then(put, () => put(t('einem anderen Gerät')));
    },
    [api, kind, id],
  );
  useEffect(
    () => () => {
      asked.current++;
      if (timer.current) clearTimeout(timer.current);
      setShown(null);
    },
    [show],
  );
  const hint = shown && (
    <div className="wl-doc__foreign" role="status">
      <span className="wl-notice">{shown.from === null ? t('In einem anderen Fenster geändert') : t('Auf {device} geändert', { device: shown.from })}</span>
    </div>
  );
  return [hint, show];
}
