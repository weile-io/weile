import { t } from '../i18n';
import type { TaskStatus } from '../api/types';

/** Phasen in Board-Reihenfolge (archiviert zuletzt; erscheint nicht als Spalte). */
export const TASK_STATUSES: readonly TaskStatus[] = ['open', 'inProgress', 'pending', 'closed', 'archived'];

/** Spalten des Boards. */
export const BOARD_COLUMNS: readonly TaskStatus[] = ['open', 'inProgress', 'pending', 'closed'];

/** Bezeichnung einer Phase für Menschen. */
export function statusLabel(s: TaskStatus): string {
  switch (s) {
    case 'open':
      return t('Offen');
    case 'inProgress':
      return t('In Arbeit');
    case 'pending':
      return t('Wartet');
    case 'closed':
      return t('Erledigt');
    case 'archived':
      return t('Archiviert');
  }
}
