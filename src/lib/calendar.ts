import type { Attendee, BlockJson, CalendarEvent, Person } from '../api/types';
import { t } from '../i18n';
import { fold } from './people';
import { DAY, formatTime } from './time';

/** In der Timeline stehen Termine bis so viele Tage voraus (vergangene alle gespeicherten). */
export const TIMELINE_FUTURE_DAYS = 7;
/** Setting: Termine in der Timeline zeigen (Standard: ja). */
export const TIMELINE_EVENTS_SETTING = 'timelineEvents';

/** Setting: eigene E-Mail-Adressen (Liste); solche Teilnehmer werden nicht vorgeschlagen. */
export const MY_EMAILS_SETTING = 'calendar.myEmails';

export const normalizeEmail = (s: string) => s.trim().toLowerCase();

/** Grobe Prüfung: etwas vor und nach genau einem @, ohne Leerzeichen. */
export const looksLikeEmail = (s: string) => /^[^\s@]+@[^\s@]+$/.test(s.trim());

/** Gespeicherte eigene Adressen, bereinigt (klein, ohne Doppelte und Unsinn). */
export function readMyEmails(v: unknown): string[] {
  if (!Array.isArray(v)) return [];
  return [...new Set(v.filter((x): x is string => typeof x === 'string').map(normalizeEmail).filter(looksLikeEmail))];
}

/** Teilnehmer ohne die eigenen Adressen. */
export const othersOf = (attendees: Attendee[], mine: readonly string[]) =>
  attendees.filter((a) => !a.email || !mine.includes(normalizeEmail(a.email)));

export const eventKey = (e: Pick<CalendarEvent, 'calendarId' | 'uid' | 'instance'>) => `${e.calendarId}|${e.uid}|${e.instance}`;

/** „9:30–10:30“, „ganztägig“ oder „ganztägig · 3 Tage“. */
export function eventTime(e: Pick<CalendarEvent, 'startAt' | 'endAt' | 'allDay'>): string {
  if (e.allDay) {
    const days = Math.round((e.endAt - e.startAt) / DAY);
    return days > 1 ? t('ganztägig · {n} Tage', { n: days }) : t('ganztägig');
  }
  return e.endAt > e.startAt ? `${formatTime(e.startAt)}–${formatTime(e.endAt)}` : formatTime(e.startAt);
}

/** „Berger, Anna“ → „Anna Berger“, Leerraum zusammengefasst. */
const commaSwap = (n: string) => {
  const m = n.match(/^\s*([^,]+),\s*(.+)$/);
  return (m ? `${m[2]} ${m[1]}` : n).trim().replace(/\s+/g, ' ');
};

export interface AttendeeMatch {
  attendee: Attendee;
  /** Bekannte Person (gleiche E-Mail, sonst gleicher Name). */
  person: Person | null;
  /** Name für eine neue Person: der Anzeigename aus dem Kalender, sonst aus der Adresse geraten. */
  name: string;
}

/** „anna.berger@example.org“ → „Anna Berger“; ohne Punkt o. Ä. der Teil vor dem @. */
export function nameFromEmail(email: string): string {
  const local = email.split('@')[0] ?? '';
  return local
    .split(/[._-]+/)
    .filter(Boolean)
    .map((w) => w.charAt(0).toUpperCase() + w.slice(1))
    .join(' ');
}

/**
 * Ordnet Teilnehmer vorhandenen Personen zu: zuerst über die E-Mail-Adresse, sonst über den
 * vollen Namen (ohne Umlaut- und Groß-/Kleinunterschiede). „Berger, Anna“ zählt wie „Anna Berger“.
 */
export function matchAttendees(attendees: Attendee[], people: Person[]): AttendeeMatch[] {
  const byEmail = new Map<string, Person>();
  const byName = new Map<string, Person>();
  for (const p of people) {
    p.emails.forEach((m) => m.value.trim() && byEmail.set(m.value.trim().toLowerCase(), p));
    const full = fold(`${p.firstName} ${p.lastName}`.trim().replace(/\s+/g, ' '));
    if (full) byName.set(full, p);
  }
  return attendees.map((a) => {
    const name = a.name.trim() ? commaSwap(a.name) : nameFromEmail(a.email);
    const person = (a.email && byEmail.get(a.email.toLowerCase())) || (a.name.trim() && byName.get(fold(name))) || null;
    return { attendee: a, person, name };
  });
}

const text = (s: string) => ({ type: 'text', text: s, styles: {} });
const paragraph = (content: unknown[]): BlockJson => ({
  id: crypto.randomUUID(),
  type: 'paragraph',
  props: { backgroundColor: 'default', textColor: 'default', textAlignment: 'left' },
  content,
  children: [],
});

/**
 * Inhalt einer neuen Notiz zu einem Termin: Teilnehmer als Erwähnungen, der Ort, dann ein leerer
 * Absatz zum Schreiben. Die Beschreibung des Termins wird nicht übernommen (bei Online-Terminen
 * meist Einwahltext).
 */
export function eventNoteBlocks(e: Pick<CalendarEvent, 'location'>, personIds: string[]): BlockJson[] {
  const blocks: BlockJson[] = [];
  if (personIds.length) {
    const content: unknown[] = [text(t('Teilnehmer: '))];
    personIds.forEach((id, i) => {
      if (i > 0) content.push(text(', '));
      content.push({ type: 'personMention', props: { personId: id } });
    });
    blocks.push(paragraph(content));
  }
  if (e.location.trim()) blocks.push(paragraph([text(t('Ort: {place}', { place: e.location.trim() }))]));
  blocks.push(paragraph([]));
  return blocks;
}
