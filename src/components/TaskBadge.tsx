import type { DocumentMeta } from '../api/types';
import { useMinuteTick } from '../lib/clock';
import { dueStatus, formatDue } from '../lib/time';
import { t, tn } from '../i18n';

/**
 * Kleines Abzeichen an Dokumentkarten: Zahl offener Aufgaben und, falls vorhanden, die nächste
 * Fälligkeit (rot, wenn überfällig). Ohne offene Aufgaben nichts.
 */
export function TaskBadge({ meta, now: clock }: { meta: Pick<DocumentMeta, 'openTasks' | 'nextDueAt' | 'nextDueAllDay'>; now: () => number }) {
  useMinuteTick(); // überfällig/heute auch nach Mitternacht richtig
  if (!meta.openTasks) return null;
  const now = clock();
  const due = meta.nextDueAt === null ? null : { at: meta.nextDueAt, allDay: meta.nextDueAllDay };
  const status = due ? dueStatus(due, now) : 'none';
  const count = tn(meta.openTasks, '1 offene Aufgabe', '{n} offene Aufgaben');
  const label = due ? t('{count}, nächste fällig {due}', { count, due: formatDue(due, now) }) : count;
  return (
    <span className={`wl-taskbadge wl-taskbadge--${status}`} title={label} aria-label={label} role="img">
      ☐ {meta.openTasks}
      {due && ` · ${formatDue(due, now)}`}
    </span>
  );
}
