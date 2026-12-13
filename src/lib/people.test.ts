import { completePerson, diffPerson, displayName, fold, formatBirthday, normalizePerson, parseBirthday, personData, personSubtitle, searchText, sortKey, splitName } from './people';

describe('Personen-Hilfen', () => {
  it('displayName wie im Rust-Kern', () => {
    expect(displayName(completePerson({ prefix: 'Dr.', firstName: ' Anna ', lastName: 'Müller' }))).toBe('Dr. Anna Müller');
    expect(displayName(completePerson({ nickname: 'Anni', company: 'ACME' }))).toBe('Anni');
    expect(displayName(completePerson({ company: 'ACME' }))).toBe('ACME');
    expect(displayName(completePerson({ emails: [{ label: '', value: 'a@b.de' }] }))).toBe('a@b.de');
    expect(displayName(completePerson({ prefix: 'Dr.' }))).toBe('Ohne Namen');
  });

  it('fold, sortKey, searchText', () => {
    expect(fold('Müller ÄÖÜ ß Éric Øre')).toBe('muller aou ss eric ore');
    expect(sortKey(completePerson({ firstName: 'Ö', lastName: 'Ä' })) < sortKey(completePerson({ lastName: 'B' }))).toBe(true);
    expect(searchText(completePerson({ lastName: 'Müller', phones: [{ label: '', value: '+49 (171) 23' }] }))).toBe('muller +49 (171) 23 4917123');
  });

  it('personSubtitle und splitName', () => {
    expect(personSubtitle({ company: 'ACME', department: '', jobTitle: 'Chef' })).toBe('ACME · Chef');
    expect(splitName('  Anna  Maria Müller ')).toEqual({ firstName: 'Anna Maria', lastName: 'Müller' });
    expect(splitName('Anna')).toEqual({ firstName: 'Anna', lastName: '' });
    expect(splitName('')).toEqual({ firstName: '', lastName: '' });
  });

  it('Geburtstag lesen und anzeigen', () => {
    expect(parseBirthday('6.12.1980')).toBe('1980-12-06');
    expect(parseBirthday('06.12.80', 2026)).toBe('1980-12-06');
    expect(parseBirthday('06.12.20', 2026)).toBe('2020-12-06');
    expect(parseBirthday('29.2.')).toBe('--02-29');
    expect(parseBirthday('1980-12-06')).toBe('1980-12-06');
    expect(parseBirthday('--12-06')).toBe('--12-06');
    expect(parseBirthday(' ')).toBe('');
    for (const bad of ['29.2.2023', '31.4.', '1.13.2000', '0.1.', 'gestern', '1980-02-30']) expect(parseBirthday(bad)).toBeNull();
    expect(formatBirthday('1980-12-06')).toBe('6.12.1980');
    expect(formatBirthday('--02-29')).toBe('29.2.');
    expect(formatBirthday('Unsinn')).toBe('Unsinn');
  });

  it('diffPerson nennt geänderte Felder, bei Textfeldern mit alt und neu', () => {
    const a = completePerson({ company: 'ACME', birthday: '--01-02' });
    const b = completePerson({ company: 'Beta', birthday: '1990-01-02', emails: [{ label: '', value: 'x@y.de' }] });
    expect(diffPerson(a, b)).toEqual([
      { field: 'company', label: 'Firma', from: 'ACME', to: 'Beta' },
      { field: 'emails', label: 'E-Mail' },
      { field: 'birthday', label: 'Geburtstag', from: '2.1.', to: '2.1.1990' },
    ]);
    expect(diffPerson(a, a)).toEqual([]);
  });

  it('normalizePerson wie im Rust-Kern; personData lässt Metadaten weg', () => {
    const n = normalizePerson(
      completePerson({
        firstName: ' A ',
        emails: [
          { label: ' Arbeit ', value: ' a@b.de ' },
          { label: 'x', value: ' ' },
        ],
        addresses: [
          { label: 'Arbeit', street: '', postalCode: '', city: '', region: '', country: '' },
          { label: '', street: '', postalCode: '', city: ' Wien ', region: '', country: '' },
        ],
      }),
    );
    expect(n.firstName).toBe('A');
    expect(n.emails).toEqual([{ label: 'Arbeit', value: 'a@b.de' }]);
    expect(n.addresses.map((a) => a.city)).toEqual(['Wien']);
    expect(() => normalizePerson(completePerson({ birthday: '31.12.' }))).toThrow(/Geburtstag/);
    const withMeta = { ...completePerson({ firstName: 'A' }), id: 'p', displayName: 'A', createdAt: 1, updatedAt: 1, deletedAt: null };
    expect(personData(withMeta)).toEqual(completePerson({ firstName: 'A' }));
  });
});
