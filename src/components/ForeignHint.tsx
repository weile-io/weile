import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react';
import { t } from '../i18n';

/** So lange steht der Hinweis, dass ein anderes Gerät das Offene geändert hat. */
export const FOREIGN_HINT_MS = 6000;

/** Der Hinweis (sonst `null`) und wie man ihn zeigt. Er rückt den Inhalt nicht. */
export function useForeignHint(): [ReactNode, () => void] {
  const [shown, setShown] = useState(false);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const show = useCallback(() => {
    if (timer.current) clearTimeout(timer.current);
    timer.current = setTimeout(() => setShown(false), FOREIGN_HINT_MS);
    setShown(true);
  }, []);
  useEffect(() => () => void (timer.current && clearTimeout(timer.current)), []);
  const hint = shown && (
    <div className="wl-doc__foreign" role="status">
      <span className="wl-notice">{t('Auf einem anderen Gerät geändert')}</span>
    </div>
  );
  return [hint || null, show];
}
