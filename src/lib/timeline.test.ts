import type { DocumentMeta } from '../api/types';
import { DAY } from './time';
import { setLang } from '../i18n';
import { axisPosition, axisRange, axisScale, axisTime, axisUsesBars, axisWindow, buildTimelineRows, rowForDay, snippetWithoutTags, visibleSpan, weekCounts } from './timeline';

const NOW = new Date(2026, 11, 6, 15, 0).getTime();
const doc = (id: string, at: number): DocumentMeta => ({
  id, title: id, anchorAt: at, anchorTz: 'Europe/Berlin', snippet: '', tags: [], createdAt: at, updatedAt: at, deletedAt: null, openTasks: 0, nextDueAt: null, nextDueAllDay: false, kind: 'note', agentCreated: false, agentChangedAt: null,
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

describe('axisScale', () => {
  const day = (d: number, m = 11) => new Date(2026, m, d).getTime();
  afterEach(() => setLang('de'));

  it('bis 10 Tage: jeder Tag mit Wochentag in der Tagesmitte, von neu nach alt', () => {
    setLang('de');
    const { labels, ticks } = axisScale({ top: day(14), bottom: day(11) });
    expect(labels.map((l) => l.text)).toEqual(['So 13.', 'Sa 12.', 'Fr 11.']);
    expect(labels[0].at).toBe(day(13) + DAY / 2);
    expect(ticks.map((k) => k.at)).toEqual([day(13), day(12)]);
  });

  it('englisch ohne Punkt hinter der Zahl', () => {
    setLang('en');
    expect(axisScale({ top: day(15), bottom: day(14) }).labels[0].text).toBe('Mon 14');
  });

  it('bis 62 Tage: nur Montage und Monatsanfänge, Monatsanfang hervorgehoben', () => {
    setLang('de');
    const { labels, ticks } = axisScale({ top: day(20), bottom: day(20, 10) });
    expect(labels.map((l) => l.text)).toEqual(['Mo 14.', 'Mo 7.', '1. Dez', 'Mo 23.']);
    expect(labels.find((l) => l.text === '1. Dez')?.strong).toBe(true);
    expect(ticks.filter((k) => k.major).map((k) => k.at)).toEqual([day(1)]);
    expect(ticks).toHaveLength(29);
  });

  it('länger: Monate, Januar als Jahreszahl, nichts am Rand', () => {
    setLang('de');
    const { labels, ticks } = axisScale({ top: day(20), bottom: day(20, 0) });
    const march = new Date(2026, 2, 1).toLocaleDateString('de-DE', { month: 'short' }).replace(/\.$/, ''); // „Mär“ oder „März“, je nach ICU
    expect(labels.map((l) => l.text)).toEqual(['Nov', 'Okt', 'Sep', 'Aug', 'Jul', 'Jun', 'Mai', 'Apr', march, 'Feb']);
    expect(labels.every((l) => l.at < day(20) && l.at > day(20, 0))).toBe(true);
    expect(ticks.find((k) => k.at === day(1, 0))).toBeUndefined(); // 1. Januar liegt vor dem Ausschnitt
    expect(axisScale({ top: day(20), bottom: new Date(2025, 9, 1).getTime() }).labels.find((l) => l.text === '2026')?.strong).toBe(true);
  });
});

describe('axisWindow', () => {
  const full = { top: new Date(2026, 11, 7).getTime(), bottom: new Date(2025, 11, 7).getTime() };
  const vis = (newest: number, oldest = newest) => ({ newest, oldest });

  it('„alles“ und kurze Bereiche zeigen den ganzen Bereich', () => {
    expect(axisWindow('all', full, null)).toEqual(full);
    const short = { top: full.top, bottom: full.top - 20 * DAY };
    expect(axisWindow('month', short, null)).toEqual(short);
  });

  it('ohne Band und nahe heute oben angeschlagen', () => {
    expect(axisWindow('week', full, null)).toEqual({ top: full.top, bottom: full.top - 7 * DAY });
    expect(axisWindow('month', full, vis(full.top - 3 * DAY))).toEqual({ top: full.top, bottom: full.top - 31 * DAY });
  });

  it('zentriert weiter hinten um das Band, auf Tagesgrenzen', () => {
    const w = axisWindow('week', full, vis(at(1, 12) - 180 * DAY, at(1, 8) - 180 * DAY));
    expect(w.top - w.bottom).toBe(7 * DAY);
    expect(new Date(w.top).getHours()).toBe(0);
    expect(w.top).toBeGreaterThan(at(1, 12) - 180 * DAY);
    expect(w.bottom).toBeLessThan(at(1, 8) - 180 * DAY);
  });

  it('bleibt stehen, solange das Band hineinpasst, und rückt sonst nach', () => {
    const band = vis(full.top - 100 * DAY);
    const w = axisWindow('month', full, band);
    expect(axisWindow('month', full, vis(band.newest - 2 * DAY), w)).toBe(w);
    const moved = axisWindow('month', full, vis(w.bottom + DAY), w);
    expect(moved).not.toBe(w);
    expect(moved.bottom).toBeLessThan(w.bottom);
  });

  it('am alten Ende nicht über den Bereich hinaus', () => {
    const w = axisWindow('year', full, vis(full.bottom + 2 * DAY));
    expect(w).toEqual(full); // ein Jahr = der ganze Bereich
    const w2 = axisWindow('month', full, vis(full.bottom + DAY));
    expect(w2.bottom).toBe(full.bottom);
    expect(w2.top - w2.bottom).toBe(31 * DAY);
  });
});

describe('axisUsesBars / weekCounts', () => {
  it('Balken erst ab gut zwei Monaten', () => {
    expect(axisUsesBars({ top: 62 * DAY, bottom: 0 })).toBe(false);
    expect(axisUsesBars({ top: 63 * DAY, bottom: 0 })).toBe(true);
  });

  it('zählt je Woche ab Montag, nur im Ausschnitt', () => {
    const r = { top: new Date(2026, 11, 14).getTime(), bottom: new Date(2026, 10, 25).getTime() };
    // 7.–13. Dez: drei; 30. Nov–6. Dez: einer; 25.–29. Nov (Woche ab 23.): einer; davor/danach nicht.
    const times = [at(13, 9), at(8, 9), at(7, 1), at(6, 22), new Date(2026, 10, 25, 10).getTime(), new Date(2026, 10, 20).getTime(), at(14, 9)];
    const weeks = weekCounts(times, r);
    expect(weeks.map((w) => w.count)).toEqual([3, 1, 1]);
    expect(weeks[0]).toMatchObject({ start: new Date(2026, 11, 7).getTime(), end: r.top });
    expect(weeks[2].start).toBe(r.bottom);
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
