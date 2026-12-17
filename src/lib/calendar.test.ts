import type { CalendarEvent, DocumentMeta, Person } from '../api/types';
import { eventNoteBlocks, eventTime, matchAttendees, nameFromEmail } from './calendar';
import { emptyPerson } from './people';
import { buildTimelineRows } from './timeline';

const person = (id: string, firstName: string, lastName: string, email = ''): Person =>
  ({
    ...emptyPerson(),
    id,
    firstName,
    lastName,
    emails: email ? [{ label: 'Arbeit', value: email }] : [],
    displayName: `${firstName} ${lastName}`,
    createdAt: 0,
    updatedAt: 0,
    deletedAt: null,
  }) as Person;

const H = 3_600_000;
const BASE = new Date(2026, 11, 17, 0, 0).getTime();

const event = (uid: string, startAt: number, extra: Partial<CalendarEvent> = {}): CalendarEvent => ({
  calendarId: 'c',
  calendarName: 'Arbeit',
  uid,
  instance: 0,
  startAt,
  endAt: startAt + H,
  allDay: false,
  tz: 'Europe/Berlin',
  summary: uid,
  location: '',
  description: '',
  attendees: [],
  noteId: null,
  ...extra,
});

describe('Kalender-Hilfen', () => {
  it('nameFromEmail rät einen Namen aus der Adresse', () => {
    expect(nameFromEmail('anna.berger@example.org')).toBe('Anna Berger');
    expect(nameFromEmail('max_muster-mann@x.de')).toBe('Max Muster Mann');
    expect(nameFromEmail('info@x.de')).toBe('Info');
  });

  it('ordnet Teilnehmer über E-Mail, sonst über den Namen zu (auch „Nachname, Vorname“)', () => {
    const people = [person('a', 'Anna', 'Berger', 'Anna.Berger@example.org'), person('s', 'Sepp', 'Hüber')];
    const m = matchAttendees(
      [
        { name: 'A. B.', email: 'anna.berger@example.org' },
        { name: 'Huber, Sepp', email: 'sepp@example.org' },
        { name: '', email: 'max.muster@example.org' },
        { name: 'Lea Novak', email: '' },
      ],
      people,
    );
    expect(m.map((x) => [x.person?.id ?? null, x.name])).toEqual([
      ['a', 'A. B.'],
      ['s', 'Sepp Huber'],
      [null, 'Max Muster'],
      [null, 'Lea Novak'],
    ]);
  });

  it('eventTime und Notizinhalt', () => {
    expect(eventTime({ startAt: BASE + 9 * H, endAt: BASE + 10.5 * H, allDay: false })).toBe('09:00–10:30');
    expect(eventTime({ startAt: BASE + 9 * H, endAt: BASE + 9 * H, allDay: false })).toBe('09:00');
    expect(eventTime({ startAt: BASE, endAt: BASE + 24 * H, allDay: true })).toBe('ganztägig');
    expect(eventTime({ startAt: BASE, endAt: BASE + 72 * H, allDay: true })).toBe('ganztägig · 3 Tage');

    const blocks = eventNoteBlocks({ location: ' Raum 2 ' }, ['a', 's']);
    expect(blocks.map((b) => b.content)).toEqual([
      [
        { type: 'text', text: 'Teilnehmer: ', styles: {} },
        { type: 'personMention', props: { personId: 'a' } },
        { type: 'text', text: ', ', styles: {} },
        { type: 'personMention', props: { personId: 's' } },
      ],
      [{ type: 'text', text: 'Ort: Raum 2', styles: {} }],
      [],
    ]);
    expect(eventNoteBlocks({ location: '' }, []).length).toBe(1);
  });

  it('Timeline: Termine ohne Notiz stehen zwischen den Dokumenten, bei gleicher Zeit nach ihnen', () => {
    const doc = { id: 'd', anchorAt: BASE + 9 * H, title: 'Notiz', kind: 'note' } as DocumentMeta;
    const rows = buildTimelineRows([doc], BASE + 12 * H, [
      event('später', BASE + 11 * H),
      event('gleich', BASE + 9 * H),
      event('mit-notiz', BASE + 10 * H, { noteId: 'd' }),
      event('gestern', BASE - 20 * H),
    ]);
    expect(rows.map((r) => (r.kind === 'doc' ? r.doc.id : r.kind === 'event' ? r.event.uid : r.kind))).toEqual([
      'day',
      'später',
      'd',
      'gleich',
      'day',
      'gestern',
    ]);
  });
});
