import { DAY, HOUR, MINUTE, daysBetween, dueStatus, formatDelta, formatDue, formatLong, formatTime, parseDue, parseGermanDay, parseGermanTime, startOfDay } from './time';

// Samstag, 6. Dezember 2026, 15:10 Ortszeit
const NOW = new Date(2026, 11, 6, 15, 10).getTime();
const at = (y: number, mo: number, d: number, h = 0, mi = 0) => new Date(y, mo - 1, d, h, mi).getTime();

describe('parseGermanTime', () => {
  it.each([
    ['jetzt', NOW],
    ['vor 2 stunden', NOW - 2 * HOUR],
    ['vor 30 min', NOW - 30 * MINUTE],
    ['in 1 woche', NOW + 7 * DAY],
    ['vor 3 tagen', NOW - 3 * DAY],
    ['gestern 15 uhr', at(2026, 12, 5, 15)],
    ['Gestern um 15:30', at(2026, 12, 5, 15, 30)],
    ['heute 9:00', at(2026, 12, 6, 9)],
    ['vorgestern', at(2026, 12, 4, 9)],
    ['morgen 8.15', at(2026, 12, 7, 8, 15)],
    ['übermorgen 7', at(2026, 12, 8, 7)],
    ['Mo 9:00', at(2026, 11, 30, 9)],
    ['montag 9h', at(2026, 11, 30, 9)],
    ['sa 10', at(2026, 12, 5, 10)],
    ['3.12. 14:00', at(2026, 12, 3, 14)],
    ['03.12.2025', at(2025, 12, 3, 9)],
    ['1.1.27 12:00', at(2027, 1, 1, 12)],
    ['14:15', at(2026, 12, 6, 14, 15)],
    ['14 uhr', at(2026, 12, 6, 14)],
  ])('%s', (input, expected) => {
    expect(parseGermanTime(input, NOW)).toBe(expected);
  });

  it.each(['', '   ', 'irgendwann', '25:00', '12:61', '31.2.', 'gestern abend'])('erkennt "%s" nicht', (input) => {
    expect(parseGermanTime(input, NOW)).toBeNull();
  });
});

describe('Formatierung', () => {
  it('formatiert Uhrzeit und Langform', () => {
    expect(formatTime(at(2026, 12, 6, 9, 5))).toBe('09:05');
    expect(formatLong(at(2026, 12, 6, 14, 32))).toBe('Sonntag, 6. Dezember 2026 · 14:32');
  });

  it.each([
    [0, '±0'],
    [20 * MINUTE, '+20 min'],
    [-(2 * HOUR + 10 * MINUTE), '−2 h 10 min'],
    [DAY + 3 * HOUR + 5 * MINUTE, '+1 Tag 3 h'],
    [-3 * DAY, '−3 Tage'],
  ])('formatDelta(%i) = %s', (ms, s) => {
    expect(formatDelta(ms)).toBe(s);
  });

  it('zählt Kalendertage', () => {
    expect(startOfDay(NOW)).toBe(at(2026, 12, 6));
    expect(daysBetween(at(2026, 12, 1, 23), at(2026, 12, 6, 1))).toBe(5);
  });
});

describe('parseDue (Fälligkeit, in die Zukunft gerichtet)', () => {
  // NOW ist Sonntag, 6. Dezember 2026, 15:10.
  it.each([
    ['heute', at(2026, 12, 6), true],
    ['morgen', at(2026, 12, 7), true],
    ['morgen 14 uhr', at(2026, 12, 7, 14), false],
    ['fr', at(2026, 12, 11), true],
    ['Freitag 9:30', at(2026, 12, 11, 9, 30), false],
    ['so', at(2026, 12, 6), true], // heute eingeschlossen
    ['nächste woche', at(2026, 12, 7), true], // Montag
    ['nächste Woche 10', at(2026, 12, 7, 10), false],
    ['3.12.', at(2027, 12, 3), true], // schon vorbei → nächstes Jahr
    ['24.12.', at(2026, 12, 24), true],
    ['3.12.2026', at(2026, 12, 3), true], // mit Jahr: wie angegeben
    ['in 3 tagen', at(2026, 12, 9), true],
    ['in 2 stunden', NOW + 2 * HOUR, false],
    ['17:00', at(2026, 12, 6, 17), false],
  ])('%s', (input, expected, allDay) => {
    expect(parseDue(input, NOW)).toEqual({ at: expected, allDay });
  });

  it('erkennt Unsinn nicht', () => {
    expect(parseDue('irgendwann', NOW)).toBeNull();
    expect(parseDue('', NOW)).toBeNull();
  });

  it('Rückwärts-Sinn von parseGermanTime bleibt', () => {
    expect(parseGermanTime('fr', NOW)).toBe(at(2026, 12, 4, 9));
    expect(parseGermanTime('3.12.', NOW)).toBe(at(2026, 12, 3, 9));
  });
});

describe('dueStatus und formatDue', () => {
  it('ganztägig ist erst ab dem Folgetag überfällig, mit Uhrzeit sofort', () => {
    expect(dueStatus({ at: at(2026, 12, 6), allDay: true }, NOW)).toBe('today');
    expect(dueStatus({ at: at(2026, 12, 5), allDay: true }, NOW)).toBe('overdue');
    expect(dueStatus({ at: at(2026, 12, 6, 15), allDay: false }, NOW)).toBe('overdue');
    expect(dueStatus({ at: at(2026, 12, 6, 16), allDay: false }, NOW)).toBe('today');
    expect(dueStatus({ at: at(2026, 12, 7), allDay: true }, NOW)).toBe('later');
  });

  it('nennt nahe Tage beim Namen, sonst Datum (mit Jahr nur, wenn nötig)', () => {
    expect(formatDue({ at: at(2026, 12, 6), allDay: true }, NOW)).toBe('heute');
    expect(formatDue({ at: at(2026, 12, 7, 14), allDay: false }, NOW)).toBe('morgen 14:00');
    expect(formatDue({ at: at(2026, 12, 5), allDay: true }, NOW)).toBe('gestern');
    expect(formatDue({ at: at(2026, 12, 11), allDay: true }, NOW)).toBe('Fr., 11. Dez.');
    expect(formatDue({ at: at(2027, 1, 4), allDay: true }, NOW)).toBe('Mo., 4. Jan. 2027');
  });
});

describe('parseGermanDay (Gehe zu …)', () => {
  // NOW ist Sonntag, 6. Dezember 2026.
  it.each([
    ['gestern', at(2026, 12, 5, 9)],
    ['am 3.11.', at(2026, 11, 3, 9)],
    ['3. November', at(2026, 11, 3, 9)],
    ['3 nov 2025', at(2025, 11, 3, 9)],
    ['3. Dez.', at(2026, 12, 3, 9)],
    ['1. März', at(2026, 3, 1, 9)],
    ['1. Maerz 2024 14 Uhr', at(2024, 3, 1, 14)],
    ['vor 2 wochen', NOW - 14 * DAY],
    ['letzten sonntag', at(2026, 11, 29, 9)],
    ['sonntag', at(2026, 12, 6, 9)],
    ['letzten Mo', at(2026, 11, 30, 9)],
    ['letzte woche', at(2026, 11, 23, 9)],
  ])('%s', (input, expected) => {
    expect(parseGermanDay(input, NOW)).toBe(expected);
  });

  it.each(['14', '2026', '14:15', 'vor 2 stunden', 'jetzt', 'verein', '31. feb', '3. foo', 'letzte', 'letzten verein', '3 tage'])(
    'kein Tag: "%s"',
    (input) => {
      expect(parseGermanDay(input, NOW)).toBeNull();
    },
  );

  it('Monatsnamen auch für Fälligkeiten (in die Zukunft: ohne Jahr das nächste Mal)', () => {
    expect(parseDue('3. März', NOW)).toEqual({ at: at(2027, 3, 3), allDay: true });
    expect(parseDue('24. dezember 18 uhr', NOW)).toEqual({ at: at(2026, 12, 24, 18), allDay: false });
  });
});
