// Zeit-Hilfen: Formatierung (deutsch) und Erkennung von Zeitangaben aus Text.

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

/** "Sa., 6. Dez." */
export function formatDay(ms: number): string {
  return new Date(ms).toLocaleDateString('de-DE', { weekday: 'short', day: 'numeric', month: 'short' });
}

/** "Samstag, 6. Dezember 2026 · 14:32" */
export function formatLong(ms: number): string {
  const day = new Date(ms).toLocaleDateString('de-DE', { weekday: 'long', day: 'numeric', month: 'long', year: 'numeric' });
  return `${day} · ${formatTime(ms)}`;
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
  if (days) parts.push(days === 1 ? '1 Tag' : `${days} Tage`);
  if (h) parts.push(`${h} h`);
  if (!days && m) parts.push(`${m} min`);
  return sign + parts.join(' ');
}

const WEEKDAYS = ['so', 'mo', 'di', 'mi', 'do', 'fr', 'sa'];
const RELATIVE_DAYS: [string, number][] = [
  ['vorgestern', -2],
  ['übermorgen', 2],
  ['gestern', -1],
  ['heute', 0],
  ['morgen', 1],
];

/**
 * Erkennt deutsche Zeitangaben relativ zu `now`:
 * "jetzt", "vor 2 Stunden", "in 30 min", "gestern 15 Uhr", "heute 9:30", "Mo 9:00",
 * "3.12. 14:00", "03.12.2026", "14:15". Ohne Uhrzeit gilt 9:00; ohne Tag gilt heute.
 * Wochentage meinen den letzten solchen Tag (heute eingeschlossen). Gibt `null` zurück,
 * wenn nichts erkannt wird.
 */
export function parseGermanTime(raw: string, now: number): number | null {
  return parseParts(raw, now, false)?.at ?? null;
}

/** Fälligkeit einer Aufgabe. `allDay`: nur ein Tag, `at` ist dann der Beginn dieses lokalen Tags. */
export interface Due {
  at: number;
  allDay: boolean;
}

/**
 * Wie `parseGermanTime`, aber in die Zukunft gerichtet: "Fr" ist der nächste Freitag (heute
 * eingeschlossen), "3.1." ohne Jahr der nächste 3. Januar, dazu "nächste Woche" (= Montag).
 * Ohne Uhrzeit ist die Fälligkeit ganztägig.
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
  const names: Record<number, string> = { [-1]: 'gestern', 0: 'heute', 1: 'morgen' };
  const sameYear = new Date(due.at).getFullYear() === new Date(now).getFullYear();
  const day =
    names[diff] ??
    new Date(due.at).toLocaleDateString('de-DE', { weekday: 'short', day: 'numeric', month: 'short', ...(sameYear ? {} : { year: 'numeric' }) });
  return due.allDay ? day : `${day} ${formatTime(due.at)}`;
}

/**
 * Ein Tag zum Hinspringen (Befehlspalette „Gehe zu …“): wie `parseGermanTime`, aber nur, wenn ein
 * Tag erkannt wurde („gestern“, „Mo“, „3.11.“, „3. November 2025“, „vor 2 Wochen“). Eine bloße
 * Uhrzeit („14“, „2026“ = 20:26) zählt nicht, sonst würde fast jede Zahl als Ziel vorgeschlagen.
 */
export function parseGermanDay(raw: string, now: number): number | null {
  const p = parseParts(raw, now, false);
  return p && p.hasDay ? p.at : null;
}

const MONTHS = ['jan', 'feb', 'mär', 'apr', 'mai', 'jun', 'jul', 'aug', 'sep', 'okt', 'nov', 'dez'];

function parseParts(raw: string, now: number, future: boolean): { at: number; hasTime: boolean; hasDay: boolean } | null {
  const s = raw.trim().toLowerCase().replace(/\s+/g, ' ').replace(/maerz|märz/g, 'mär');
  if (!s) return null;
  if (s === 'jetzt' || s === 'now') return { at: now, hasTime: true, hasDay: false };

  const rel = s.match(/^(vor|in) (\d+) ?(min|minute|minuten|h|std|stunde|stunden|tag|tage|tagen|woche|wochen)$/);
  if (rel) {
    const n = Number(rel[2]);
    const byDay = rel[3].startsWith('t') || rel[3].startsWith('w');
    const unit = rel[3].startsWith('m') ? MINUTE : rel[3].startsWith('t') ? DAY : rel[3].startsWith('w') ? 7 * DAY : HOUR;
    return { at: now + (rel[1] === 'vor' ? -1 : 1) * n * unit, hasTime: !byDay, hasDay: byDay };
  }

  const today = new Date(now);
  let day: Date | null = null;
  let rest = ` ${s} `.replace(/ am /g, ' ');
  // „letzten Montag“: der Montag davor, auch wenn heute Montag ist. „letzte Woche“: deren Montag.
  const last = / letzte[nrs]? /.test(rest);
  rest = rest.replace(/ letzte[nrs]? /g, ' ');
  if (!future && last && rest.includes(' woche ')) {
    day = new Date(today.getFullYear(), today.getMonth(), today.getDate() - ((today.getDay() + 6) % 7) - 7);
    rest = rest.replace(' woche ', ' ');
  }

  if (future && rest.includes(' nächste woche ')) {
    day = new Date(today.getFullYear(), today.getMonth(), today.getDate() + ((8 - today.getDay()) % 7 || 7));
    rest = rest.replace(' nächste woche ', ' ');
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
    const wd = rest.match(/ (so|mo|di|mi|do|fr|sa)[a-z]*\.? /);
    if (wd) {
      const target = WEEKDAYS.indexOf(wd[1]);
      let diff = future ? (target - today.getDay() + 7) % 7 : -((today.getDay() - target + 7) % 7);
      if (!future && last && diff === 0) diff = -7;
      day = new Date(today.getFullYear(), today.getMonth(), today.getDate() + diff);
      rest = rest.replace(wd[0], ' ');
    }
  }
  if (!day) {
    const dm = rest.match(/ (\d{1,2})\.(\d{1,2})\.(\d{2,4})? /);
    if (dm) {
      let year = dm[3] ? (dm[3].length === 2 ? 2000 + Number(dm[3]) : Number(dm[3])) : today.getFullYear();
      const month = Number(dm[2]) - 1;
      const date = Number(dm[1]);
      if (future && !dm[3] && new Date(year, month, date).getTime() < startOfDay(now)) year += 1;
      day = new Date(year, month, date);
      if (day.getMonth() !== month || day.getDate() !== date) return null;
      rest = rest.replace(dm[0], ' ');
    }
  }
  if (!day) {
    // „3. Dezember“, „3 dez 2025“, „3. Dez.“
    const mn = rest.match(/ (\d{1,2})\.? ([a-zä]{3})[a-zä]*\.?(?: (\d{4}))? /);
    const month = mn ? MONTHS.indexOf(mn[2]) : -1;
    if (mn && month >= 0) {
      let year = mn[3] ? Number(mn[3]) : today.getFullYear();
      const date = Number(mn[1]);
      if (!mn[3] && future && new Date(year, month, date).getTime() < startOfDay(now)) year += 1;
      day = new Date(year, month, date);
      if (day.getMonth() !== month || day.getDate() !== date) return null;
      rest = rest.replace(mn[0], ' ');
    }
  }
  if (last && !day) return null; // „letzte“ ohne erkannten Tag

  rest = rest.replace(/ um /g, ' ').replace(/ uhr /g, ' ').trim();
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
