import { DAY, HOUR, MINUTE, daysBetween, formatDelta, formatLong, formatTime, parseGermanTime, startOfDay } from './time';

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
