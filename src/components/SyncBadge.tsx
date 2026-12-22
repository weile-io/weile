import type { SyncStatus } from '../api/types';
import { useMinuteTick } from '../lib/clock';
import { count, syncLine } from '../lib/sync';
import { t, tn } from '../i18n';
import { SyncIcon } from './icons';

/** Zeichen für den Abgleich in der Kopfzeile, nur bei eingeschaltetem Sync. */
export function SyncBadge({ status, now, onOpen }: { status: SyncStatus | null | undefined; now: () => number; onOpen: () => void }) {
  useMinuteTick();
  if (!status?.available || !status.enabled) return null;
  const line = syncLine(status, now());
  const open = status.openConflicts + status.openQuestions;
  const waiting = open > 0 ? `, ${tn(open, '{n} Stelle wartet auf eine Entscheidung', '{n} Stellen warten auf eine Entscheidung', { n: count(open) })}` : '';
  return (
    <button
      type="button"
      className="wl-btn wl-btn--quiet wl-syncbadge"
      aria-label={t('Sync: {state}', { state: line.plain }) + waiting}
      title={t('Sync: {state}', { state: line.text }) + waiting}
      onClick={onOpen}
    >
      <SyncIcon kind={line.kind} />
      {open > 0 && <span className="wl-syncbadge__count">{open > 99 ? '99+' : open}</span>}
    </button>
  );
}
