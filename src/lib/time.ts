// Zeit-Hilfen: Formatierung (in der Oberflächensprache) und Erkennung von Zeitangaben aus Text.
// Die Erkennung versteht Deutsch und Englisch, unabhängig von der Oberflächensprache (F24).

import { dateLocale, t, tn } from '../i18n';

export const MINUTE = 60_000;
export const HOUR = 60 * MINUTE;
export const DAY = 24 * HOUR;

export function localTimeZone(): string {
  return Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC';
}

const pad = (n: number) => String(n).padStart(2, '0');

export function formatTime(ms: number): string {
  const d = new Date(ms);
  return `${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

/** "Sa., 6. Dez." bzw. "Sat, Dec 6" */
export function formatDay(ms: number): string {
  return new Date(ms).toLocaleDateString(dateLocale(), { weekday: 'short', day: 'numeric', month: 'short' });
}

/** "Samstag, 6. Dezember 2026" bzw. "Saturday, December 6, 2026" */
export function formatLongDay(ms: number): string {
  return new Date(ms).toLocaleDateString(dateLocale(), { weekday: 'long', day: 'numeric', month: 'long', year: 'numeric' });
}

/** "Samstag, 6. Dezember 2026 · 14:32" */
export function formatLong(ms: number): string {
  return `${formatLongDay(ms)} · ${formatTime(ms)}`;
}

/** Beginn des lokalen Kalendertags. */
export function startOfDay(ms: number): number {
  const d = new Date(ms);
  return new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
}

/** Ganze Kalendertage zwischen zwei Zeitpunkten (sommerzeitfest). */
export function daysBetween(a: number, b: number): number {
  return Math.round((startOfDay(b) - startOfDay(a)) / DAY);
}

/** Relativer Abstand, z. B. "+2 h 10 min", "−1 Tag 3 h", "±0". */
export function formatDelta(ms: number): string {
  let m = Math.round(Math.abs(ms) / MINUTE);
  if (m === 0) return '±0';
  const sign = ms < 0 ? '−' : '+';
  const days = Math.floor(m / 1440);
  m -= days * 1440;
  const h = Math.floor(m / 60);
  m -= h * 60;
  const parts: string[] = [];
  if (days) parts.push(tn(days, '1 Tag', '{n} Tage'));
  if (h) parts.push(`${h} h`);
  if (!days && m) parts.push(`${m} min`);
  return sign + parts.join(' ');
}

/** Wochentage, deutsch und englisch, als ganze Wörter (sonst wäre „someday“ ein Sonntag). */
const WEEKDAY_WORDS: string[][] = [
  ['so', 'son', 'sonntag', 'sun', 'sunday'],
  ['mo', 'mon', 'montag', 'monday'],
  ['di', 'dienstag', 'tue', 'tues', 'tuesday'],
  ['mi', 'mittwoch', 'wed', 'wednesday'],
  ['do', 'don', 'donnerstag', 'thu', 'thur', 'thurs', 'thursday'],
  ['fr', 'fre', 'freitag', 'fri', 'friday'],
  ['sa', 'sam', 'samstag', 'sat', 'saturday'],
];
const WEEKDAY = new Map(WEEKDAY_WORDS.flatMap((words, day) => words.map((w): [string, number] => [w, day])));
// Längere Wendungen zuerst („day after tomorrow“ enthält „tomorrow“).
const RELATIVE_DAYS: [string, number][] = [
  ['day before yesterday', -2],
  ['day after tomorrow', 2],
  ['vorgestern', -2],
  ['übermorgen', 2],
  ['yesterday', -1],
  ['tomorrow', 1],
  ['gestern', -1],
  ['heute', 0],
  ['today', 0],
  ['morgen', 1],
];

/**
 * Erkennt Zeitangaben relativ zu `now`, deutsch und englisch:
 * "jetzt", "vor 2 Stunden", "in 30 min", "gestern 15 Uhr", "heute 9:30", "Mo 9:00",
 * "3.12. 14:00", "03.12.2026", "14:15", "now", "2 hours ago", "yesterday 3pm", "Mon 9:00",
 * "Dec 3 2:30 pm", "3 December 2025", "2026-12-03". Ohne Uhrzeit gilt 9:00; ohne Tag gilt heute.
 * Wochentage meinen den letzten solchen Tag (heute eingeschlossen). Gibt `null` zurück,
 * wenn nichts erkannt wird.
 */
export function parseTime(raw: string, now: number): number | null {
  return parseParts(raw, now, false)?.at ?? null;
}

/** Fälligkeit einer Aufgabe. `allDay`: nur ein Tag, `at` ist dann der Beginn dieses lokalen Tags. */
export interface Due {
  at: number;
  allDay: boolean;
}

/**
 * Wie `parseTime`, aber in die Zukunft gerichtet: "Fr" ist der nächste Freitag (heute
 * eingeschlossen), "3.1." ohne Jahr der nächste 3. Januar, dazu "nächste Woche"/"next week"
 * (= Montag). Ohne Uhrzeit ist die Fälligkeit ganztägig.
 */
export function parseDue(raw: string, now: number): Due | null {
  const p = parseParts(raw, now, true);
  if (!p) return null;
  return p.hasTime ? { at: p.at, allDay: false } : { at: startOfDay(p.at), allDay: true };
}

/** Überfällig, heute oder später fällig (ganztägig: überfällig erst ab dem Folgetag). */
export function dueStatus(due: Due, now: number): 'overdue' | 'today' | 'later' {
  const today = startOfDay(now);
  if (due.allDay ? due.at < today : due.at < now) return 'overdue';
  return startOfDay(due.at) === today ? 'today' : 'later';
}

/** Kurz, für Chips: "heute", "morgen 14:00", "gestern", "Fr., 12. Dez.", mit Jahr, wenn nicht dieses Jahr. */
export function formatDue(due: Due, now: number): string {
  const diff = daysBetween(now, due.at);
  const names: Record<number, string> = { [-1]: t('gestern'), 0: t('heute'), 1: t('morgen') };
  const sameYear = new Date(due.at).getFullYear() === new Date(now).getFullYear();
  const day =
    names[diff] ??
    new Date(due.at).toLocaleDateString(dateLocale(), { weekday: 'short', day: 'numeric', month: 'short', ...(sameYear ? {} : { year: 'numeric' }) });
  return due.allDay ? day : `${day} ${formatTime(due.at)}`;
}

/**
 * Ein Tag zum Hinspringen (Befehlspalette „Gehe zu …“): wie `parseTime`, aber nur, wenn ein
 * Tag erkannt wurde („gestern“, „Mo“, „3.11.“, „3. November 2025“, „vor 2 Wochen“, „last Monday“).
 * Eine bloße Uhrzeit („14“, „2026“ = 20:26) zählt nicht, sonst würde fast jede Zahl als Ziel
 * vorgeschlagen.
 */
export function parseDay(raw: string, now: number): number | null {
  const p = parseParts(raw, now, false);
  return p && p.hasDay ? p.at : null;
}

/** Monatsanfänge, deutsch und englisch („mär“ und „mar“, „okt“ und „oct“ …). */
const MONTHS: Record<string, number> = {
  jan: 0, feb: 1, mär: 2, mar: 2, apr: 3, mai: 4, may: 4, jun: 5,
  jul: 6, aug: 7, sep: 8, okt: 9, oct: 9, nov: 10, dez: 11, dec: 11,
};
const month = (word: string): number => MONTHS[word.slice(0, 3)] ?? -1;

const UNITS =
  'min|mins|minute|minuten|minutes|h|hr|hrs|std|stunde|stunden|hour|hours|tag|tage|tagen|day|days|woche|wochen|week|weeks';

/**
 * Englische 12-Stunden-Zeit („3pm“, „3:30 p.m.“, „12 am“) in 24 Stunden umschreiben. Stunden über
 * 12 bleiben stehen: „15 am Montag“ ist deutsch (am = an dem).
 */
function from12h(s: string): string {
  return s.replace(/(^| )(\d{1,2})(?::(\d{2}))? ?([ap])\.?m\.?(?= |$)/g, (all, pre: string, h: string, m: string | undefined, ap: string) => {
    const hours = Number(h);
    if (hours < 1 || hours > 12) return all;
    return `${pre}${(hours % 12) + (ap === 'p' ? 12 : 0)}:${m ?? '00'}`;
  });
}

/** Datum aus Tag, Monat (0–11) und Jahr; `null`, wenn es den Tag nicht gibt (31.2.). */
function makeDay(year: number, monthIndex: number, date: number, future: boolean, hasYear: boolean, now: number): Date | null {
  let y = year;
  if (future && !hasYear && new Date(y, monthIndex, date).getTime() < startOfDay(now)) y += 1;
  const d = new Date(y, monthIndex, date);
  return d.getMonth() === monthIndex && d.getDate() === date ? d : null;
}

function parseParts(raw: string, now: number, future: boolean): { at: number; hasTime: boolean; hasDay: boolean } | null {
  const lower = raw.trim().toLowerCase().replace(/\s+/g, ' ').replace(/maerz|märz/g, 'mär');
  const s = from12h(lower);
  if (s === 'jetzt' || s === 'now') return { at: now, hasTime: true, hasDay: false };

  const rel = s.match(new RegExp(`^(?:(vor|in) (\\d+) ?(${UNITS})|(\\d+) ?(${UNITS}) ago)$`));
  if (rel) {
    const n = Number(rel[2] ?? rel[4]);
    const word = rel[3] ?? rel[5];
    const back = rel[1] === 'vor' || rel[4] !== undefined;
    const c = word[0];
    const byDay = c === 't' || c === 'd' || c === 'w';
    const unit = c === 'm' ? MINUTE : c === 't' || c === 'd' ? DAY : c === 'w' ? 7 * DAY : HOUR;
    return { at: now + (back ? -1 : 1) * n * unit, hasTime: !byDay, hasDay: byDay };
  }

  const today = new Date(now);
  let day: Date | null = null;
  let rest = ` ${s} `.replace(/ (?:am|on) /g, ' ');
  // „letzten Montag“/„last Monday“: der Montag davor, auch wenn heute Montag ist.
  // „letzte Woche“/„last week“: deren Montag.
  const last = / (?:letzte[nrs]?|last) /.test(rest);
  rest = rest.replace(/ (?:letzte[nrs]?|last) /g, ' ');
  if (!future && last && / (?:woche|week) /.test(rest)) {
    day = new Date(today.getFullYear(), today.getMonth(), today.getDate() - ((today.getDay() + 6) % 7) - 7);
    rest = rest.replace(/ (?:woche|week) /, ' ');
  }

  if (future && / (?:nächste woche|next week) /.test(rest)) {
    day = new Date(today.getFullYear(), today.getMonth(), today.getDate() + ((8 - today.getDay()) % 7 || 7));
    rest = rest.replace(/ (?:nächste woche|next week) /, ' ');
  }
  if (!day) {
    for (const [word, offset] of RELATIVE_DAYS) {
      if (rest.includes(` ${word} `)) {
        day = new Date(today.getFullYear(), today.getMonth(), today.getDate() + offset);
        rest = rest.replace(` ${word} `, ' ');
        break;
      }
    }
  }
  if (!day) {
    const wd = [...rest.matchAll(/ ([a-z]+)\.?(?= )/g)].find((m) => WEEKDAY.has(m[1]));
    if (wd) {
      const target = WEEKDAY.get(wd[1])!;
      let diff = future ? (target - today.getDay() + 7) % 7 : -((today.getDay() - target + 7) % 7);
      if (!future && last && diff === 0) diff = -7;
      day = new Date(today.getFullYear(), today.getMonth(), today.getDate() + diff);
      rest = rest.replace(`${wd[0]} `, ' ');
    }
  }
  if (!day) {
    // 2026-12-03
    const iso = rest.match(/ (\d{4})-(\d{1,2})-(\d{1,2}) /);
    if (iso) {
      day = makeDay(Number(iso[1]), Number(iso[2]) - 1, Number(iso[3]), future, true, now);
      if (!day) return null;
      rest = rest.replace(iso[0], ' ');
    }
  }
  if (!day) {
    const dm = rest.match(/ (\d{1,2})\.(\d{1,2})\.(\d{2,4})? /);
    if (dm) {
      const year = dm[3] ? (dm[3].length === 2 ? 2000 + Number(dm[3]) : Number(dm[3])) : today.getFullYear();
      day = makeDay(year, Number(dm[2]) - 1, Number(dm[1]), future, !!dm[3], now);
      if (!day) return null;
      rest = rest.replace(dm[0], ' ');
    }
  }
  if (!day) {
    // „3. Dezember“, „3 dez 2025“, „3. Dez.“, „3rd of December 2025“
    const mn = rest.match(/ (\d{1,2})(?:\.|st|nd|rd|th)? (?:of )?([a-zä]{3})[a-zä]*\.?,?(?: (\d{4}))? /);
    // „Dec 3“, „December 3rd, 2025“
    const nm = mn && month(mn[2]) >= 0 ? null : rest.match(/ ([a-zä]{3})[a-zä]*\.? (\d{1,2})(?:st|nd|rd|th)?,?(?: (\d{4}))? /);
    const hit = mn && month(mn[2]) >= 0 ? { all: mn[0], date: mn[1], m: mn[2], year: mn[3] } : nm && month(nm[1]) >= 0 ? { all: nm[0], date: nm[2], m: nm[1], year: nm[3] } : null;
    if (hit) {
      day = makeDay(hit.year ? Number(hit.year) : today.getFullYear(), month(hit.m), Number(hit.date), future, !!hit.year, now);
      if (!day) return null;
      rest = rest.replace(hit.all, ' ');
    }
  }
  if (last && !day) return null; // „letzte“ ohne erkannten Tag

  rest = rest.replace(/ (?:um|at) /g, ' ').replace(/ uhr /g, ' ').trim();
  let hours = 9;
  let minutes = 0;
  if (rest) {
    const tm = rest.match(/^(\d{1,2})(?::|\.|h)?(\d{2})?(?: ?uhr)?$/);
    if (!tm) return null;
    hours = Number(tm[1]);
    minutes = tm[2] ? Number(tm[2]) : 0;
    if (hours > 23 || minutes > 59) return null;
  } else if (!day) {
    return null;
  }
  const base = day ?? new Date(today.getFullYear(), today.getMonth(), today.getDate());
  base.setHours(hours, minutes, 0, 0);
  return { at: base.getTime(), hasTime: rest !== '', hasDay: day !== null };
}
