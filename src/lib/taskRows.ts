import type { Task, TaskStatus } from '../api/types';

/** Eine Zeile der Aufgabenansicht. `wasDone` = Stand beim Laden; bestimmt den Abschnitt, damit nichts springt. */
export interface Row extends Task {
  wasDone: boolean;
  /** Phase beim Laden; bestimmt den Abschnitt bei „Nach Phase“, damit Abhaken nichts springen lässt. */
  wasStatus: TaskStatus;
}

export const taskKey = (t: Pick<Task, 'documentId' | 'blockId'>) => `${t.documentId}/${t.blockId}`;

export const newRow = (t: Task): Row => ({ ...t, wasDone: t.checked, wasStatus: t.status });

/**
 * `rows` mit dem neu geladenen Stand: Was schon dasteht, bleibt an seinem Platz und in seinem Abschnitt; Neues kommt
 * dazu, bei seinem Dokument. Was es nicht mehr gibt (oder archiviert wurde), geht.
 */
export function mergeRows(rows: Row[], tasks: Task[]): Row[] {
  const now = new Map(tasks.map((t) => [taskKey(t), t]));
  const out = rows.flatMap((r) => {
    const t = now.get(taskKey(r));
    return t ? [{ ...t, wasDone: r.wasDone, wasStatus: r.wasStatus }] : [];
  });
  tasks.forEach((t, i) => {
    if (out.some((r) => taskKey(r) === taskKey(t))) return;
    const row = newRow(t);
    if (row.wasDone) {
      // Erledigte stehen nach dem Zeitpunkt des Abhakens, das neueste zuerst.
      const older = out.findIndex((r) => r.wasDone && (r.checkedAt ?? 0) < (row.checkedAt ?? 0));
      out.splice(older < 0 ? out.length : older, 0, row);
      return;
    }
    const before = tasks.slice(0, i).reverse();
    /** Stelle hinter der letzten offenen Zeile, für die `test` gilt; 0, wenn es keine gibt. */
    const behind = (test: (r: Row) => boolean) => out.findLastIndex((r) => !r.wasDone && test(r)) + 1;
    const sameDoc = (r: Task) => r.documentId === t.documentId;
    if (behind(sameDoc)) {
      const previous = before.find((b) => sameDoc(b) && behind((r) => taskKey(r) === taskKey(b)));
      out.splice(previous ? behind((r) => taskKey(r) === taskKey(previous)) : out.findIndex((r) => !r.wasDone && sameDoc(r)), 0, row);
    } else {
      // Hinter das letzte Dokument davor, von dem hier etwas steht: Kein Dokument zerfällt in zwei Gruppen.
      const previous = before.find((b) => behind((r) => r.documentId === b.documentId));
      out.splice(previous ? behind((r) => r.documentId === previous.documentId) : 0, 0, row);
    }
  });
  return out;
}
