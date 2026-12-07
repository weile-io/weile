import type { DocumentMeta } from '../api/types';
import { DAY, daysBetween, formatDay, startOfDay } from './time';

export type TimelineRow =
  | { kind: 'day'; key: string; label: string; day: number }
  /** Leere Tage zwischen `older` und `newer` (beide Tagesanfänge, ausschließlich). */
  | { kind: 'gap'; key: string; label: string; days: number; older: number; newer: number }
  | { kind: 'doc'; key: string; doc: DocumentMeta };

/**
 * Gruppiert Dokumente (absteigend nach Ankerzeit) nach Kalendertag und fügt Lücken ein,
 * wenn zwischen zwei Tagen mit Einträgen leere Tage liegen.
 */
export function buildTimelineRows(docs: DocumentMeta[], now: number): TimelineRow[] {
  const sorted = [...docs].sort((a, b) => b.anchorAt - a.anchorAt);
  const rows: TimelineRow[] = [];
  const today = startOfDay(now);
  let lastDay: number | null = null;
  for (const doc of sorted) {
    const day = startOfDay(doc.anchorAt);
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
            label: gap === 1 ? '1 Tag ohne Einträge' : `${gap} Tage ohne Einträge`,
          });
      }
      const rel = day === today ? 'Heute · ' : daysBetween(day, today) === 1 ? 'Gestern · ' : day > today ? 'Zukunft · ' : '';
      rows.push({ kind: 'day', key: `day-${day}`, day, label: rel + formatDay(doc.anchorAt) });
      lastDay = day;
    }
    rows.push({ kind: 'doc', key: doc.id, doc });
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
