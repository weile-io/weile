import { dateLocale, getLang, t, tn } from '../i18n';
import type { CalendarEvent, DocumentMeta } from '../api/types';
import { eventKey } from './calendar';
import { DAY, daysBetween, formatDay, startOfDay } from './time';

export type TimelineRow =
  | { kind: 'day'; key: string; label: string; day: number }
  /** Leere Tage zwischen `older` und `newer` (beide Tagesanfänge, ausschließlich). */
  | { kind: 'gap'; key: string; label: string; days: number; older: number; newer: number }
  | { kind: 'doc'; key: string; doc: DocumentMeta }
  /** Termin aus einem Kalender-Abo, zu dem es noch keine Notiz gibt. */
  | { kind: 'event'; key: string; event: CalendarEvent };

/**
 * Gruppiert Dokumente und Termine (absteigend nach Zeit; bei Gleichstand das Dokument zuerst)
 * nach Kalendertag und fügt Lücken ein, wenn zwischen zwei Tagen mit Einträgen leere Tage liegen.
 * Termine mit Notiz fehlen (die Notiz steht ja da).
 */
export function buildTimelineRows(docs: DocumentMeta[], now: number, events: CalendarEvent[] = []): TimelineRow[] {
  type Item = { at: number; doc: DocumentMeta; event?: undefined } | { at: number; event: CalendarEvent; doc?: undefined };
  const items: Item[] = [
    ...docs.map((doc) => ({ at: doc.anchorAt, doc })),
    ...events.filter((e) => !e.noteId).map((event) => ({ at: event.startAt, event })),
  ];
  const sorted = items.sort((a, b) => b.at - a.at || Number(!!a.event) - Number(!!b.event));
  const rows: TimelineRow[] = [];
  const today = startOfDay(now);
  let lastDay: number | null = null;
  for (const item of sorted) {
    const day = startOfDay(item.at);
    if (day !== lastDay) {
      if (lastDay !== null) {
        const gap = daysBetween(day, lastDay) - 1;
        if (gap > 0)
          rows.push({
            kind: 'gap',
            key: `gap-${day}`,
            days: gap,
            older: day,
            newer: lastDay,
            label: tn(gap, '1 Tag ohne Einträge', '{n} Tage ohne Einträge'),
          });
      }
      const rel = day === today ? t('Heute · ') : daysBetween(day, today) === 1 ? t('Gestern · ') : day > today ? t('Zukunft · ') : '';
      rows.push({ kind: 'day', key: `day-${day}`, day, label: rel + formatDay(item.at) });
      lastDay = day;
    }
    if (item.doc) rows.push({ kind: 'doc', key: item.doc.id, doc: item.doc });
    else rows.push({ kind: 'event', key: `event-${eventKey(item.event)}`, event: item.event });
  }
  return rows;
}

/**
 * Zeile, zu der „Gehe zu <Tag>“ springt: der Tag selbst (`exact`), sonst die Lücke, in die er
 * fällt, sonst der nächste ältere Tag bzw. (Tag liegt nach allen Einträgen) die oberste Zeile.
 * `null` ohne Zeilen.
 */
export function rowForDay(rows: TimelineRow[], day: number): { key: string; exact: boolean } | null {
  const target = startOfDay(day);
  for (const r of rows) {
    if (r.kind === 'day' && r.day === target) return { key: r.key, exact: true };
    if (r.kind === 'gap' && r.older < target && target < r.newer) return { key: r.key, exact: false };
    if (r.kind === 'day' && r.day < target) return { key: r.key, exact: false };
  }
  const lastDay = [...rows].reverse().find((r) => r.kind === 'day');
  return lastDay ? { key: lastDay.key, exact: false } : null;
}

export interface AxisRange {
  /** Oberes Ende (neuester Zeitpunkt). */
  top: number;
  /** Unteres Ende (ältester Zeitpunkt). */
  bottom: number;
}

/** Bereich der Zeitachse: vom Ende des heutigen (bzw. neuesten) Tages bis zum Beginn des ältesten. */
export function axisRange(docs: DocumentMeta[], now: number): AxisRange {
  const times = docs.map((d) => d.anchorAt);
  const newest = Math.max(now, ...times);
  const oldest = Math.min(now - 7 * DAY, ...times);
  return { top: startOfDay(newest) + DAY, bottom: startOfDay(oldest) };
}

/** Position (0 = oben, 1 = unten) eines Zeitpunkts auf der Achse. */
export function axisPosition(ms: number, r: AxisRange): number {
  return Math.min(1, Math.max(0, (r.top - ms) / (r.top - r.bottom)));
}

/** Zeitpunkt zu einer Position, auf 5 Minuten gerundet. */
export function axisTime(fraction: number, r: AxisRange): number {
  const ms = r.top - Math.min(1, Math.max(0, fraction)) * (r.top - r.bottom);
  return Math.round(ms / 300_000) * 300_000;
}

/** Zoomstufe der Zeitachse: welcher Zeitraum auf die Achse passt. `all` = alles wie früher. */
export type AxisZoom = 'week' | 'month' | 'year' | 'all';
export const AXIS_ZOOMS: AxisZoom[] = ['week', 'month', 'year', 'all'];
export const AXIS_ZOOM_SETTING = 'timelineAxisZoom';
const ZOOM_SPAN: Record<Exclude<AxisZoom, 'all'>, number> = { week: 7 * DAY, month: 31 * DAY, year: 365 * DAY };

export function isAxisZoom(v: unknown): v is AxisZoom {
  return typeof v === 'string' && (AXIS_ZOOMS as string[]).includes(v);
}

/**
 * Ausschnitt der Achse für eine Zoomstufe. Er folgt dem in der Liste sichtbaren Zeitraum: Der
 * bisherige Ausschnitt (`prev`) bleibt, solange das Band mit etwas Rand hineinpasst; sonst wird
 * neu um das Band zentriert, auf Tagesgrenzen und innerhalb des ganzen Bereichs `full`. Nahe am
 * oberen Ende (heute) bleibt die Achse oben angeschlagen, damit „jetzt“ zu sehen ist.
 */
export function axisWindow(
  zoom: AxisZoom,
  full: AxisRange,
  visible: { newest: number; oldest: number } | null,
  prev: AxisRange | null = null,
): AxisRange {
  if (zoom === 'all') return full;
  const span = ZOOM_SPAN[zoom];
  if (full.top - full.bottom <= span) return full;
  if (prev && prev.top - prev.bottom === span && prev.top <= full.top && prev.bottom >= full.bottom) {
    if (!visible) return prev;
    const m = span * 0.08;
    const roomTop = prev.top === full.top ? 0 : m;
    const roomBottom = prev.bottom === full.bottom ? 0 : m;
    if (visible.newest <= prev.top - roomTop && visible.oldest >= prev.bottom + roomBottom) return prev;
  }
  let top: number;
  if (!visible || full.top - visible.newest < span / 2) top = full.top;
  else if (visible.newest - visible.oldest > span * 0.8) top = visible.newest + span * 0.1;
  else top = (visible.newest + visible.oldest) / 2 + span / 2;
  top = Math.min(full.top, startOfDay(top - 1) + DAY);
  let bottom = top - span;
  if (bottom < full.bottom) {
    bottom = full.bottom;
    top = bottom + span;
  }
  return { top, bottom };
}

/** Lange Ausschnitte zeigen Wochenbalken statt Punkte und Monate statt Tage. */
export function axisUsesBars(r: AxisRange): boolean {
  return r.top - r.bottom > 62 * DAY;
}

/** Beschriftung (Mitte des Tages/Monats) und Striche (Tages-/Monatsgrenzen) der Achse. */
export interface AxisScale {
  labels: { at: number; text: string; strong: boolean }[];
  ticks: { at: number; major: boolean }[];
}

function weekday(ms: number): string {
  return new Date(ms).toLocaleDateString(dateLocale(), { weekday: 'short' }).replace(/\.$/, '');
}
function monthName(ms: number): string {
  return new Date(ms).toLocaleDateString(dateLocale(), { month: 'short' }).replace(/\.$/, '');
}
/** „14.“ bzw. „14“ */
function dayNumber(ms: number): string {
  return getLang() === 'de' ? `${new Date(ms).getDate()}.` : String(new Date(ms).getDate());
}

/**
 * Maßstab eines Ausschnitts von oben (neu) nach unten (alt). Bis 10 Tage: jeder Tag mit
 * Wochentag. Bis 62 Tage: Tagesstriche, beschriftet nur Montage und Monatsanfänge. Länger:
 * Monate, Januar mit der Jahreszahl; Beschriftungen, die näher als `minGap` (Anteil der Höhe)
 * beieinander oder am Rand lägen, entfallen.
 */
export function axisScale(r: AxisRange, minGap = 0.03): AxisScale {
  const labels: AxisScale['labels'] = [];
  const ticks: AxisScale['ticks'] = [];
  const days = (r.top - r.bottom) / DAY;
  const inside = (ms: number) => ms > r.bottom && ms < r.top;
  if (days <= 62) {
    for (let d = startOfDay(r.top - 1); d >= r.bottom - DAY / 2; d = startOfDay(d - DAY / 2)) {
      const date = new Date(d);
      const first = date.getDate() === 1;
      if (inside(d)) ticks.push({ at: d, major: first });
      const at = d + DAY / 2;
      if (!inside(at)) continue;
      if (days <= 10) labels.push({ at, text: `${weekday(d)} ${dayNumber(d)}`, strong: date.getDay() === 1 });
      else if (first) labels.push({ at, text: getLang() === 'de' ? `1. ${monthName(d)}` : `${monthName(d)} 1`, strong: true });
      else if (date.getDay() === 1 && date.getDate() > 3 && new Date(d + DAY).getDate() !== 1)
        labels.push({ at, text: `${weekday(d)} ${dayNumber(d)}`, strong: false });
    }
    return { labels, ticks };
  }
  const span = r.top - r.bottom;
  let lastAt = Infinity;
  const m = new Date(r.top - 1);
  m.setDate(1);
  m.setHours(0, 0, 0, 0);
  for (; m.getTime() >= r.bottom - 31 * DAY; m.setMonth(m.getMonth() - 1)) {
    const start = m.getTime();
    if (inside(start)) ticks.push({ at: start, major: m.getMonth() === 0 });
    const at = start + 15 * DAY;
    const pos = (r.top - at) / span;
    if (pos < minGap / 2 || pos > 1 - minGap / 2 || (lastAt - at) / span < minGap) continue;
    const jan = m.getMonth() === 0;
    labels.push({ at, text: jan ? String(m.getFullYear()) : monthName(start), strong: jan });
    lastAt = at;
  }
  return { labels, ticks };
}

/** Einträge je Kalenderwoche (ab Montag) innerhalb des Ausschnitts, von neu nach alt. */
export function weekCounts(times: number[], r: AxisRange): { start: number; end: number; count: number }[] {
  const counts = new Map<number, number>();
  for (const at of times) {
    if (at < r.bottom || at >= r.top) continue;
    const day = startOfDay(at);
    const monday = startOfDay(day - ((new Date(day).getDay() + 6) % 7) * DAY + DAY / 2);
    counts.set(monday, (counts.get(monday) ?? 0) + 1);
  }
  return [...counts]
    .sort((a, b) => b[0] - a[0])
    .map(([start, count]) => ({ start: Math.max(start, r.bottom), end: Math.min(startOfDay(start + 7.5 * DAY), r.top), count }));
}

/** Ein Eintrag der Liste mit seiner Lage im Fenster (in Pixeln). */
export interface PlacedEntry {
  anchorAt: number;
  top: number;
  bottom: number;
}

/**
 * Zeitspanne der Einträge, die zwischen `viewTop` und `viewBottom` (mindestens zur Hälfte) zu sehen
 * sind – für das Band auf der Achse. `null`, wenn keiner sichtbar ist.
 */
export function visibleSpan(entries: PlacedEntry[], viewTop: number, viewBottom: number): { newest: number; oldest: number } | null {
  const seen = entries.filter((e) => {
    const mid = (e.top + e.bottom) / 2;
    return mid >= viewTop && mid <= viewBottom;
  });
  if (seen.length === 0) return null;
  const times = seen.map((e) => e.anchorAt);
  return { newest: Math.max(...times), oldest: Math.min(...times) };
}

/**
 * Textanfang ohne die Tags des Dokuments – die stehen in der Timeline schon als Chips daneben.
 * Leerzeichen vor Satzzeichen, die dadurch entstehen, werden mit entfernt.
 */
export function snippetWithoutTags(snippet: string, tags: string[]): string {
  if (tags.length === 0) return snippet;
  const escaped = tags.map((t) => t.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'));
  const re = new RegExp(`(^|\\s)#(?:${escaped.join('|')})(?=$|[\\s.,:;!?)\\]}…])`, 'giu');
  return snippet
    .replace(re, '$1')
    .replace(/\s+([.,:;!?)\]}…])/g, '$1')
    .replace(/\s+/g, ' ')
    .trim();
}
