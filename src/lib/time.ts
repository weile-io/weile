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
  const s = raw.trim().toLowerCase().replace(/\s+/g, ' ');
  if (!s) return null;
  if (s === 'jetzt' || s === 'now') return now;

  const rel = s.match(/^(vor|in) (\d+) ?(min|minute|minuten|h|std|stunde|stunden|tag|tage|tagen|woche|wochen)$/);
  if (rel) {
    const n = Number(rel[2]);
    const unit = rel[3].startsWith('m') ? MINUTE : rel[3].startsWith('t') ? DAY : rel[3].startsWith('w') ? 7 * DAY : HOUR;
    return now + (rel[1] === 'vor' ? -1 : 1) * n * unit;
  }

  const today = new Date(now);
  let day: Date | null = null;
  let rest = ` ${s} `;

  for (const [word, offset] of RELATIVE_DAYS) {
    if (rest.includes(` ${word} `)) {
      day = new Date(today.getFullYear(), today.getMonth(), today.getDate() + offset);
      rest = rest.replace(` ${word} `, ' ');
      break;
    }
  }
  if (!day) {
    const wd = rest.match(/ (so|mo|di|mi|do|fr|sa)[a-z]*\.? /);
    if (wd) {
      const diff = (today.getDay() - WEEKDAYS.indexOf(wd[1]) + 7) % 7;
      day = new Date(today.getFullYear(), today.getMonth(), today.getDate() - diff);
      rest = rest.replace(wd[0], ' ');
    }
  }
  if (!day) {
    const dm = rest.match(/ (\d{1,2})\.(\d{1,2})\.(\d{2,4})? /);
    if (dm) {
      const year = dm[3] ? (dm[3].length === 2 ? 2000 + Number(dm[3]) : Number(dm[3])) : today.getFullYear();
      const month = Number(dm[2]) - 1;
      const date = Number(dm[1]);
      day = new Date(year, month, date);
      if (day.getMonth() !== month || day.getDate() !== date) return null;
      rest = rest.replace(dm[0], ' ');
    }
  }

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
  return base.getTime();
}
