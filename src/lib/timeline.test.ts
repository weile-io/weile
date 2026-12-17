import type { DocumentMeta } from '../api/types';
import { DAY } from './time';
import { axisLabels, axisPosition, axisRange, axisTime, buildTimelineRows, rowForDay, snippetWithoutTags, visibleSpan } from './timeline';

const NOW = new Date(2026, 11, 6, 15, 0).getTime();
const doc = (id: string, at: number): DocumentMeta => ({
  id, title: id, anchorAt: at, anchorTz: 'Europe/Berlin', snippet: '', tags: [], createdAt: at, updatedAt: at, deletedAt: null, openTasks: 0, nextDueAt: null, nextDueAllDay: false, kind: 'note',
});
const at = (d: number, h: number) => new Date(2026, 11, d, h).getTime();

describe('buildTimelineRows', () => {
  it('gruppiert nach Tag, sortiert absteigend und fügt Lücken ein', () => {
    const rows = buildTimelineRows([doc('a', at(2, 10)), doc('b', at(6, 9)), doc('c', at(6, 14)), doc('d', at(5, 8))], NOW);
    expect(rows.map((r) => (r.kind === 'doc' ? r.doc.id : r.kind === 'event' ? r.event.uid : `${r.kind}:${r.label}`))).toEqual([
      expect.stringMatching(/^day:Heute · /),
      'c',
      'b',
      expect.stringMatching(/^day:Gestern · /),
      'd',
      'gap:2 Tage ohne Einträge',
      expect.stringMatching(/^day:Mi/),
      'a',
    ]);
  });

  it('kennzeichnet einen einzelnen leeren Tag und Zukunft', () => {
    const rows = buildTimelineRows([doc('f', at(8, 9)), doc('x', at(4, 9))], NOW);
    expect(rows[0]).toMatchObject({ kind: 'day', label: expect.stringMatching(/^Zukunft/) });
    expect(rows.find((r) => r.kind === 'gap')).toMatchObject({ label: '3 Tage ohne Einträge' });
    const one = buildTimelineRows([doc('y', at(6, 9)), doc('z', at(4, 9))], NOW);
    expect(one.find((r) => r.kind === 'gap')).toMatchObject({ label: '1 Tag ohne Einträge', days: 1 });
  });

  it('liefert nichts für keine Dokumente', () => {
    expect(buildTimelineRows([], NOW)).toEqual([]);
  });
});

describe('Zeitachse', () => {
  it('reicht mindestens eine Woche zurück und bis Tagesende', () => {
    const r = axisRange([], NOW);
    expect(r.top).toBe(new Date(2026, 11, 7).getTime());
    expect(r.bottom).toBe(new Date(2026, 10, 29).getTime());
  });

  it('rechnet Position und Zeit hin und zurück (auf 5 min gerundet)', () => {
    const r = axisRange([doc('a', NOW - 20 * DAY)], NOW);
    const pos = axisPosition(NOW, r);
    expect(Math.abs(axisTime(pos, r) - NOW)).toBeLessThanOrEqual(150_000);
    expect(axisPosition(r.top + DAY, r)).toBe(0);
    expect(axisPosition(r.bottom - DAY, r)).toBe(1);
    expect(axisTime(2, r)).toBe(r.bottom);
  });
});

describe('rowForDay', () => {
  const rows = buildTimelineRows([doc('a', at(2, 10)), doc('c', at(6, 14)), doc('d', at(5, 8))], NOW);
  const day = (d: number) => new Date(2026, 11, d).getTime();
  it('Tag mit Einträgen: genau dessen Überschrift', () => {
    expect(rowForDay(rows, at(5, 20))).toEqual({ key: `day-${day(5)}`, exact: true });
  });
  it('Tag in einer Lücke: die Lücke', () => {
    expect(rowForDay(rows, at(3, 9))).toEqual({ key: `gap-${day(2)}`, exact: false });
    expect(rowForDay(rows, at(4, 9))).toEqual({ key: `gap-${day(2)}`, exact: false });
  });
  it('nach allen Einträgen: oberste Zeile; vor allen: älteste Tageszeile', () => {
    expect(rowForDay(rows, at(20, 9))).toEqual({ key: `day-${day(6)}`, exact: false });
    expect(rowForDay(rows, at(1, 9))).toEqual({ key: `day-${day(2)}`, exact: false });
    expect(rowForDay([], at(1, 9))).toBeNull();
  });
});

describe('snippetWithoutTags', () => {
  it('entfernt die Tags des Dokuments, auch vor Satzzeichen', () => {
    expect(snippetWithoutTags('Spielplan drucken #verein', ['verein'])).toBe('Spielplan drucken');
    expect(snippetWithoutTags('Besprochen mit Anna #projekt. Danach #Idee, fertig', ['projekt', 'idee'])).toBe(
      'Besprochen mit Anna. Danach, fertig',
    );
  });

  it('lässt fremde Tags, Wortteile und Texte ohne Tags stehen', () => {
    expect(snippetWithoutTags('#vereinsheim und #sonst', ['verein'])).toBe('#vereinsheim und #sonst');
    expect(snippetWithoutTags('Kaffee Spielkarten', [])).toBe('Kaffee Spielkarten');
  });
});

describe('axisLabels', () => {
  const day = (d: number) => new Date(2026, 11, d).getTime();

  it('beschriftet jeden Tag in der Tagesmitte, von neu nach alt', () => {
    const labels = axisLabels({ top: day(14), bottom: day(11) });
    expect(labels.map((l) => l.text)).toEqual(['13.', '12.', '11.']);
    expect(labels[0].day).toBe(day(13));
    expect(labels[0].at).toBe(day(13) + DAY / 2);
  });

  it('dünnt bei langen Zeiträumen aus', () => {
    const labels = axisLabels({ top: day(31), bottom: new Date(2026, 9, 1).getTime() }, 10);
    expect(labels.length).toBeLessThanOrEqual(10);
    expect(labels[0].text).toBe('30.');
  });
});

describe('visibleSpan', () => {
  const e = (anchorAt: number, top: number) => ({ anchorAt, top, bottom: top + 60 });

  it('nimmt Einträge, deren Mitte im Fenster liegt', () => {
    const list = [e(500, -100), e(400, 20), e(300, 200), e(200, 380), e(100, 700)];
    expect(visibleSpan(list, 60, 420)).toEqual({ newest: 300, oldest: 200 });
  });

  it('liefert null, wenn nichts zu sehen ist', () => {
    expect(visibleSpan([e(1, 900)], 0, 500)).toBeNull();
    expect(visibleSpan([], 0, 500)).toBeNull();
  });
});
