import { t, tn } from '../i18n';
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

/** Beschriftung eines Tages auf der Zeitachse: steht in der Tagesmitte, nicht an der Grenze. */
export interface AxisLabel {
  day: number; // Tagesbeginn
  at: number; // Position der Beschriftung (Mittag)
  text: string;
}

/**
 * Tagesbeschriftungen der Achse von oben (neu) nach unten (alt). Bei langen Zeiträumen wird nur
 * jeder n-te Tag beschriftet, damit sich höchstens `max` Beschriftungen die Achse teilen.
 */
export function axisLabels(r: AxisRange, max = 24): AxisLabel[] {
  const days: number[] = [];
  for (let t = startOfDay(r.top - DAY / 2); t >= r.bottom; t = startOfDay(t - DAY / 2)) days.push(t);
  const step = Math.max(1, Math.ceil(days.length / max));
  return days
    .filter((_, i) => i % step === 0)
    .map((day) => ({ day, at: day + DAY / 2, text: `${new Date(day).getDate()}.` }));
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
