import type { Task, TaskStatus } from '../api/types';

/**
 * Sortierung der Aufgabenansicht (Liste und Board), gemerkt in `tasks.sort`.
 * - `due`: Fällige in Überfällig/Heute/Demnächst, die übrigen je Dokument, neuestes zuerst (Standard).
 * - `newest` / `oldest`: alle je Dokument nach dessen Zeitpunkt.
 * - `phase`: In Arbeit, Wartet, Offen; darin je Dokument, neuestes zuerst.
 */
export type TaskSort = 'due' | 'newest' | 'oldest' | 'phase';
export const TASK_SORTS: readonly TaskSort[] = ['due', 'newest', 'oldest', 'phase'];
export const TASK_SORT_SETTING = 'tasks.sort';

export const isTaskSort = (v: unknown): v is TaskSort => typeof v === 'string' && (TASK_SORTS as readonly string[]).includes(v);

/** Reihenfolge der Abschnitte bei `phase` (offene Aufgaben). */
export const PHASE_ORDER: readonly TaskStatus[] = ['inProgress', 'pending', 'open'];

type Sortable = Pick<Task, 'documentId' | 'dueAt' | 'status'> & { document: Pick<Task['document'], 'anchorAt'> };

/** Nach Zeitpunkt des Dokuments; Aufgaben eines Dokuments bleiben zusammen und in Dokument-Reihenfolge. */
const byDocument = (dir: 1 | -1) => (a: Sortable, b: Sortable) =>
  dir * (a.document.anchorAt - b.document.anchorAt) || a.documentId.localeCompare(b.documentId);

const rank = (s: TaskStatus) => {
  const i = PHASE_ORDER.indexOf(s);
  return i < 0 ? PHASE_ORDER.length : i;
};

/** Vergleich für eine Sortierung; stabil zu verwenden (`Array.prototype.sort` ist stabil). */
export function taskComparator(sort: TaskSort): (a: Sortable, b: Sortable) => number {
  const newest = byDocument(-1);
  switch (sort) {
    case 'oldest':
      return byDocument(1);
    case 'newest':
      return newest;
    case 'phase':
      return (a, b) => rank(a.status) - rank(b.status) || newest(a, b);
    case 'due':
      return (a, b) => (a.dueAt ?? Infinity) - (b.dueAt ?? Infinity) || newest(a, b);
  }
}

export const sortTasks = <T extends Sortable>(tasks: T[], sort: TaskSort): T[] => [...tasks].sort(taskComparator(sort));
