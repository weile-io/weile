import type { Task } from '../api/types';
import { mergeRows, newRow, taskKey } from './taskRows';

const task = (documentId: string, blockId: string, more: Partial<Task> = {}) =>
  ({ documentId, blockId, text: blockId, checked: false, checkedAt: null, dueAt: null, dueAllDay: false, status: 'open', document: { id: documentId }, ...more }) as Task;
const done = (documentId: string, blockId: string, checkedAt: number) => task(documentId, blockId, { checked: true, status: 'closed', checkedAt });
const keys = (rows: Task[]) => rows.map(taskKey);

describe('mergeRows', () => {
  it('lässt jede Zeile an ihrem Platz und in ihrem Abschnitt', () => {
    const rows = [task('A', '1'), task('A', '2'), task('B', '1'), done('C', '1', 5)].map(newRow);
    // A/1 ist jetzt erledigt und steht deshalb im neuen Stand am Ende, C/1 wieder offen.
    const next = mergeRows(rows, [task('A', '2', { text: 'neu' }), task('B', '1'), task('C', '1'), done('A', '1', 9)]);
    expect(keys(next)).toEqual(['A/1', 'A/2', 'B/1', 'C/1']);
    expect(next.map((r) => [r.checked, r.wasDone, r.wasStatus])).toEqual([
      [true, false, 'open'],
      [false, false, 'open'],
      [false, false, 'open'],
      [false, true, 'closed'],
    ]);
    expect(next[1].text).toBe('neu');
  });

  it('fügt Neues bei seinem Dokument ein und trennt keine Gruppe', () => {
    const rows = [task('A', '1'), task('A', '3'), task('C', '1'), done('D', '1', 5), done('D', '2', 3)].map(newRow);
    const next = mergeRows(rows, [
      task('Z', '1'),
      task('A', '0'),
      task('A', '1'),
      task('A', '2'),
      task('B', '1'),
      task('B', '2'),
      task('C', '1'),
      done('A', '3', 9),
      done('D', '1', 5),
      done('E', '1', 4),
      done('D', '2', 3),
    ]);
    expect(keys(next)).toEqual(['Z/1', 'A/0', 'A/1', 'A/2', 'A/3', 'B/1', 'B/2', 'C/1', 'D/1', 'E/1', 'D/2']);
  });

  it('nimmt weg, was es nicht mehr gibt', () => {
    expect(mergeRows([newRow(task('A', '1')), newRow(task('B', '1'))], [task('B', '1')]).map(taskKey)).toEqual(['B/1']);
    expect(mergeRows([], [task('B', '1')])).toEqual([newRow(task('B', '1'))]);
  });
});
