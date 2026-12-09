import type { PersonData } from '../api/types';
import { completePerson, emptyPerson } from './people';
import { parseVcards, peopleToVcards, personToVcard } from './vcard';

const full: PersonData = {
  prefix: 'Dr.',
  firstName: 'Anna Maria',
  lastName: 'Müller',
  nickname: 'Anni',
  company: 'ACME; GmbH',
  department: 'Einkauf, Süd',
  jobTitle: 'Leitung',
  emails: [
    { label: 'Arbeit', value: 'anna@acme.example' },
    { label: 'Privat', value: 'anna@home.example' },
  ],
  phones: [
    { label: 'Mobil', value: '+49 170 1234567' },
    { label: 'Zentrale', value: '+49 89 0' },
  ],
  addresses: [{ label: 'Arbeit', street: 'Hauptstraße 1', postalCode: '80331', city: 'München', region: 'Bayern', country: 'Deutschland' }],
  urls: [{ label: 'LinkedIn', value: 'https://www.linkedin.com/in/x' }],
  birthday: '1980-12-06',
  note: 'Mag Kaffee.\nZweite Zeile; mit Komma, und \\ Backslash',
};

describe('vCard schreiben und lesen', () => {
  it('Rundreise erhält alle Angaben', () => {
    const text = personToVcard(full, 'id-1');
    expect(text.startsWith('BEGIN:VCARD\r\nVERSION:3.0\r\n')).toBe(true);
    expect(text).toContain('N:Müller;Anna Maria;;Dr.;\r\n');
    expect(text).toContain('ORG:ACME\\; GmbH;Einkauf\\, Süd\r\n');
    expect(text).toContain('TEL;TYPE=CELL:+49 170 1234567');
    expect(text).toContain('item1.X-ABLabel:Zentrale');
    expect(text).toContain('UID:id-1');
    const { people, warnings } = parseVcards(text);
    expect(warnings).toEqual([]);
    expect(people).toEqual([full]);
  });

  it('faltet lange Zeilen nach 75 Bytes, ohne UTF-8-Zeichen zu zerteilen', () => {
    const p = completePerson({ firstName: 'Ä', note: 'ü'.repeat(100) });
    const text = personToVcard(p);
    for (const line of text.split('\r\n')) expect(new TextEncoder().encode(line).length).toBeLessThanOrEqual(75);
    expect(parseVcards(text).people[0].note).toBe('ü'.repeat(100));
  });

  it('Geburtstag ohne Jahr (Apple-Schreibweise) und mehrere Karten', () => {
    const a = completePerson({ firstName: 'A', birthday: '--02-29' });
    const b = completePerson({ lastName: 'B' });
    const text = peopleToVcards([a, { ...b, id: 'x' }]);
    expect(text).toContain('BDAY;X-APPLE-OMIT-YEAR=1604:1604-02-29');
    expect(parseVcards(text).people.map((p) => [p.firstName, p.lastName, p.birthday])).toEqual([
      ['A', '', '--02-29'],
      ['', 'B', ''],
    ]);
  });

  it('nur Firma: ORG ohne Abteilung', () => {
    const text = personToVcard(completePerson({ company: 'Nur Firma' }));
    expect(text).toContain('ORG:Nur Firma\r\n');
    expect(text).toContain('FN:Nur Firma');
    expect(parseVcards(text).people[0]).toEqual(completePerson({ company: 'Nur Firma' }));
    expect(personToVcard(completePerson({ department: 'Abt' }))).toContain('ORG:;Abt\r\n');
  });
});

describe('vCard lesen (fremde Dateien)', () => {
  it('vCard 2.1 mit Quoted-Printable, nackten Typen und gefalteten Zeilen', () => {
    const text = [
      'BEGIN:VCARD',
      'VERSION:2.1',
      'N;CHARSET=UTF-8;ENCODING=QUOTED-PRINTABLE:M=C3=BCller;J=C3=B6rg;;;',
      'FN:Jörg Müller',
      'TEL;WORK;VOICE:+49 89 123',
      'TEL;CELL:0170 9',
      'EMAIL;INTERNET;HOME:j@x.example',
      'NOTE;ENCODING=QUOTED-PRINTABLE;CHARSET=UTF-8:Erste =',
      'Zeile',
      'ORG:Firma;Abt A;Abt B',
      'TITLE:Chef',
      ' in',
      'BDAY:19700131',
      'PHOTO;ENCODING=BASE64;TYPE=JPEG:AAAA',
      'END:VCARD',
    ].join('\n');
    const [p] = parseVcards(text).people;
    expect(p.lastName).toBe('Müller');
    expect(p.firstName).toBe('Jörg');
    expect(p.phones).toEqual([
      { label: 'Arbeit', value: '+49 89 123' },
      { label: 'Mobil', value: '0170 9' },
    ]);
    expect(p.emails).toEqual([{ label: 'Privat', value: 'j@x.example' }]);
    expect(p.note).toBe('Erste Zeile');
    expect(p.company).toBe('Firma');
    expect(p.department).toBe('Abt A / Abt B');
    expect(p.jobTitle).toBe('Chefin');
    expect(p.birthday).toBe('1970-01-31');
  });

  it('vCard 4.0: FN ohne N, ROLE als Position, Apple-Bezeichnungen, ADR mit Postfach, tel:-URI', () => {
    const text = [
      'BEGIN:VCARD',
      'VERSION:4.0',
      'FN:Clara Zander',
      'ROLE:Beraterin',
      'item1.EMAIL;type=INTERNET:c@z.example',
      'item1.X-ABLabel:_$!<Other>!$_',
      'item2.URL:https://z.example',
      'item2.X-ABLabel:_$!<HomePage>!$_',
      'TEL;VALUE=uri;TYPE="work,voice":tel:+43-1-234',
      'ADR;TYPE=home:12;Hinterhaus;Gasse 3;Wien;;1010;Österreich',
      'BDAY:--0315',
      'END:VCARD',
    ].join('\r\n');
    const [p] = parseVcards(text).people;
    expect([p.firstName, p.lastName]).toEqual(['Clara', 'Zander']);
    expect(p.jobTitle).toBe('Beraterin');
    expect(p.emails).toEqual([{ label: 'Sonstige', value: 'c@z.example' }]);
    expect(p.urls).toEqual([{ label: 'Website', value: 'https://z.example' }]);
    expect(p.phones).toEqual([{ label: 'Arbeit', value: '+43-1-234' }]);
    expect(p.addresses).toEqual([{ label: 'Privat', street: 'Gasse 3, Hinterhaus, Postfach 12', postalCode: '1010', city: 'Wien', region: '', country: 'Österreich' }]);
    expect(p.birthday).toBe('--03-15');
  });

  it('Firmenkarte (FN = ORG) bekommt keinen Personennamen', () => {
    const { people } = parseVcards('BEGIN:VCARD\nVERSION:3.0\nFN:ACME\nORG:ACME\nEND:VCARD\n');
    expect(people[0]).toEqual({ ...emptyPerson(), company: 'ACME' });
  });

  it('ungültiger Geburtstag wird gemeldet, leere Karten übersprungen, Müll ignoriert', () => {
    const text = [
      'Müll vor der Karte',
      'BEGIN:VCARD',
      'FN:Kaputt Datum',
      'BDAY:1980-02-30',
      'END:VCARD',
      'BEGIN:VCARD',
      'VERSION:3.0',
      'END:VCARD',
      'END:VCARD',
    ].join('\n');
    const { people, warnings } = parseVcards(text);
    expect(people).toHaveLength(1);
    expect(people[0].birthday).toBe('');
    expect(warnings).toEqual(['Kaputt Datum: Geburtstag „1980-02-30“ nicht erkannt', 'Leere Karte übersprungen']);
    expect(parseVcards('')).toEqual({ people: [], warnings: [] });
  });

  it('BOM, Byte-Reihenfolge und unbekannter Zeichensatz', () => {
    const text = '﻿BEGIN:VCARD\nN;ENCODING=QUOTED-PRINTABLE;CHARSET=GIBTSNICHT:Gr=C3=BC=C3=9F;;;;\nEND:VCARD';
    expect(parseVcards(text).people[0].lastName).toBe('Grüß');
  });
});
