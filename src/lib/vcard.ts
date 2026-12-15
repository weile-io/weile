// vCard lesen (2.1, 3.0, 4.0) und schreiben (3.0).
// Grundlage: RFC 2426 (3.0) und RFC 6350 (4.0) aus Trainingswissen; die Apple-Erweiterungen
// (`itemN.X-ABLabel`, `X-APPLE-OMIT-YEAR`) sind übliche Praxis, aber nicht standardisiert.

import { t } from '../i18n';
import type { LabeledValue, PersonData, PostalAddress } from '../api/types';
import { completePerson, displayName, emptyPerson, parseBirthday, splitName } from './people';

interface Line {
  group: string;
  name: string;
  params: Map<string, string[]>;
  /** Parameter ohne Namen (vCard 2.1, z. B. `TEL;WORK;VOICE:`). */
  bare: string[];
  value: string;
}

export interface ParsedVcards {
  people: PersonData[];
  /** Hinweise zu Einträgen, die nicht übernommen werden konnten. */
  warnings: string[];
}

/** Zeilen entfalten: Fortsetzungszeilen beginnen mit Leerzeichen/Tab; bei Quoted-Printable endet eine Zeile mit `=`. */
function unfold(text: string): string[] {
  const raw = text.replace(/^\uFEFF/, '').split(/\r\n|\r|\n/);
  const out: string[] = [];
  for (const line of raw) {
    const prev = out.length ? out[out.length - 1] : null;
    if (prev !== null && /^[ \t]/.test(line)) {
      out[out.length - 1] = prev + line.slice(1);
    } else if (prev !== null && /QUOTED-PRINTABLE/i.test(prev.split(':')[0]) && prev.endsWith('=')) {
      out[out.length - 1] = prev.slice(0, -1) + line;
    } else {
      out.push(line);
    }
  }
  return out;
}

/** Stelle des ersten `:` außerhalb von Anführungszeichen. */
function colonAt(line: string): number {
  let quoted = false;
  for (let i = 0; i < line.length; i++) {
    if (line[i] === '"') quoted = !quoted;
    else if (line[i] === ':' && !quoted) return i;
  }
  return -1;
}

function parseLine(line: string): Line | null {
  const c = colonAt(line);
  if (c < 0) return null;
  const [head, ...paramParts] = line.slice(0, c).split(';');
  const dot = head.lastIndexOf('.');
  const params = new Map<string, string[]>();
  const bare: string[] = [];
  for (const p of paramParts) {
    const eq = p.indexOf('=');
    if (eq < 0) {
      bare.push(p.toUpperCase());
      continue;
    }
    const key = p.slice(0, eq).toUpperCase();
    const vals = p
      .slice(eq + 1)
      .split(',')
      .map((v) => v.replace(/^"|"$/g, ''));
    params.set(key, [...(params.get(key) ?? []), ...vals]);
  }
  return {
    group: dot >= 0 ? head.slice(0, dot).toLowerCase() : '',
    name: head.slice(dot + 1).toUpperCase(),
    params,
    bare,
    value: line.slice(c + 1),
  };
}

function decodeQuotedPrintable(s: string, charset: string): string {
  const bytes: number[] = [];
  for (let i = 0; i < s.length; i++) {
    if (s[i] === '=' && /^[0-9A-Fa-f]{2}$/.test(s.slice(i + 1, i + 3))) {
      bytes.push(parseInt(s.slice(i + 1, i + 3), 16));
      i += 2;
    } else {
      bytes.push(...new TextEncoder().encode(s[i]));
    }
  }
  try {
    return new TextDecoder(charset || 'utf-8').decode(new Uint8Array(bytes));
  } catch {
    return new TextDecoder('utf-8').decode(new Uint8Array(bytes));
  }
}

/** Wert entschlüsseln (Quoted-Printable aus vCard 2.1), noch ohne Text-Escaping aufzulösen. */
function rawValue(l: Line): string {
  const enc = (l.params.get('ENCODING')?.[0] ?? (l.bare.includes('QUOTED-PRINTABLE') ? 'QUOTED-PRINTABLE' : '')).toUpperCase();
  return enc === 'QUOTED-PRINTABLE' ? decodeQuotedPrintable(l.value, l.params.get('CHARSET')?.[0] ?? '') : l.value;
}

function unescape(s: string): string {
  return s.replace(/\\(.)/g, (_, c: string) => (c === 'n' || c === 'N' ? '\n' : c));
}

/** An nicht maskierten `;` teilen, dann jedes Teil entschlüsseln. */
function components(s: string): string[] {
  const out: string[] = [];
  let cur = '';
  for (let i = 0; i < s.length; i++) {
    if (s[i] === '\\' && i + 1 < s.length) {
      cur += s[i] + s[i + 1];
      i++;
    } else if (s[i] === ';') {
      out.push(cur);
      cur = '';
    } else cur += s[i];
  }
  out.push(cur);
  return out.map((x) => unescape(x).trim());
}

const TYPE_LABELS: Record<string, string> = {
  WORK: 'Arbeit',
  HOME: 'Privat',
  CELL: 'Mobil',
  MOBILE: 'Mobil',
  FAX: 'Fax',
  PAGER: 'Pager',
  OTHER: 'Sonstige',
};

const APPLE_LABELS: Record<string, string> = {
  mobile: 'Mobil',
  home: 'Privat',
  work: 'Arbeit',
  other: 'Sonstige',
  homepage: 'Website',
  main: 'Zentrale',
  iphone: 'iPhone',
  workfax: 'Fax',
  homefax: 'Fax',
};

function labelOf(l: Line, groupLabels: Map<string, string>): string {
  const custom = l.group ? groupLabels.get(l.group) : undefined;
  if (custom) return custom;
  const types = [...(l.params.get('TYPE') ?? []), ...l.bare].map((t) => t.toUpperCase());
  // Mobil/Fax vor Arbeit/Privat: „TEL;TYPE=WORK,CELL“ ist ein Diensthandy, „Mobil“ sagt mehr.
  for (const type of ['CELL', 'MOBILE', 'FAX', 'PAGER', 'WORK', 'HOME', 'OTHER']) if (types.includes(type)) return t(TYPE_LABELS[type]);
  return '';
}

/** `19801206`, `1980-12-06`, `--1206`, `--12-06`, `1980-12-06T…`; mit `X-APPLE-OMIT-YEAR` ohne Jahr. */
function parseBday(l: Line): string | null {
  const v = unescape(rawValue(l)).trim();
  const m = v.match(/^(\d{4}|--)-?(\d{2})-?(\d{2})(?:T.*)?$/);
  if (!m) return null;
  const omit = l.params.get('X-APPLE-OMIT-YEAR')?.[0];
  const year = m[1] === '--' || m[1] === omit ? '-' : m[1];
  return parseBirthday(`${year}-${m[2]}-${m[3]}`) || null;
}

/** Liest alle Karten aus einer .vcf-Datei. Fotos, Kategorien und Unbekanntes werden übergangen. */
export function parseVcards(text: string): ParsedVcards {
  const people: PersonData[] = [];
  const warnings: string[] = [];
  let card: Line[] | null = null;
  for (const raw of unfold(text)) {
    const l = parseLine(raw);
    if (!l) continue;
    if (l.name === 'BEGIN' && l.value.trim().toUpperCase() === 'VCARD') {
      card = [];
    } else if (l.name === 'END' && l.value.trim().toUpperCase() === 'VCARD') {
      if (card) {
        const { person, warning } = cardToPerson(card);
        if (person) people.push(person);
        if (warning) warnings.push(warning);
      }
      card = null;
    } else if (card) {
      card.push(l);
    }
  }
  return { people, warnings };
}

function cardToPerson(lines: Line[]): { person: PersonData | null; warning?: string } {
  const p = emptyPerson();
  const groupLabels = new Map<string, string>();
  for (const l of lines) {
    if (l.name === 'X-ABLABEL' && l.group) {
      const v = unescape(rawValue(l)).trim();
      const apple = v.match(/^_\$!<(.+)>!\$_$/);
      groupLabels.set(l.group, apple ? (APPLE_LABELS[apple[1].toLowerCase()] ? t(APPLE_LABELS[apple[1].toLowerCase()]) : apple[1]) : v);
    }
  }
  let fn = '';
  let role = '';
  let warning: string | undefined;
  for (const l of lines) {
    const value = rawValue(l);
    const text = () => unescape(value).trim();
    switch (l.name) {
      case 'N': {
        const [family = '', given = '', additional = '', prefix = ''] = components(value);
        p.lastName = family;
        p.firstName = [given, additional].filter(Boolean).join(' ');
        p.prefix = prefix;
        break;
      }
      case 'FN':
        fn = text();
        break;
      case 'NICKNAME':
        p.nickname = text().split(',')[0].trim();
        break;
      case 'ORG': {
        const [company = '', ...units] = components(value);
        p.company = company;
        p.department = units.filter(Boolean).join(' / ');
        break;
      }
      case 'TITLE':
        p.jobTitle = text();
        break;
      case 'ROLE':
        role = text();
        break;
      case 'EMAIL':
      case 'TEL':
      case 'URL': {
        const v = text();
        if (!v) break;
        const entry: LabeledValue = { label: labelOf(l, groupLabels), value: l.name === 'TEL' ? v.replace(/^tel:/i, '') : v };
        (l.name === 'EMAIL' ? p.emails : l.name === 'TEL' ? p.phones : p.urls).push(entry);
        break;
      }
      case 'ADR': {
        const [pobox = '', ext = '', street = '', city = '', region = '', postalCode = '', country = ''] = components(value);
        const a: PostalAddress = {
          label: labelOf(l, groupLabels),
          street: [street, ext, pobox && t('Postfach {n}', { n: pobox })].filter(Boolean).join(', '),
          postalCode,
          city,
          region,
          country,
        };
        if (a.street || a.postalCode || a.city || a.region || a.country) p.addresses.push(a);
        break;
      }
      case 'BDAY': {
        const b = parseBday(l);
        if (b) p.birthday = b;
        else warning = t('Geburtstag „{value}“ nicht erkannt', { value: text() });
        break;
      }
      case 'NOTE':
        p.note = text();
        break;
    }
  }
  if (!p.jobTitle) p.jobTitle = role;
  if (!p.firstName && !p.lastName && fn && fn !== p.company) Object.assign(p, splitName(fn));
  const name = displayName(p);
  if (name === t('Ohne Namen') && !p.phones.length && !p.note) return { person: null, warning: t('Leere Karte übersprungen') };
  return { person: completePerson(p), warning: warning && `${name}: ${warning}` };
}

// ---------------------------------------------------------------------- Schreiben

function escapeText(s: string): string {
  return s.replace(/\\/g, '\\\\').replace(/\r\n|\r|\n/g, '\\n').replace(/,/g, '\\,').replace(/;/g, '\\;');
}

/** Zeile nach höchstens 75 Bytes falten (RFC 2426, 2.6), ohne UTF-8-Zeichen zu zerteilen. */
function fold(line: string): string {
  const enc = new TextEncoder();
  const out: string[] = [];
  let cur = '';
  let bytes = 0;
  for (const ch of line) {
    const n = enc.encode(ch).length;
    const limit = out.length ? 74 : 75; // Fortsetzungszeilen beginnen mit einem Leerzeichen
    if (bytes + n > limit) {
      out.push(cur);
      cur = '';
      bytes = 0;
    }
    cur += ch;
    bytes += n;
  }
  out.push(cur);
  return out.join('\r\n ');
}

// Beide Sprachen: Bezeichnungen hängen von der Oberflächensprache beim Anlegen ab (F24).
const LABEL_TYPES: Record<string, string> = {
  arbeit: 'WORK',
  work: 'WORK',
  privat: 'HOME',
  home: 'HOME',
  mobil: 'CELL',
  mobile: 'CELL',
  fax: 'FAX',
  pager: 'PAGER',
};

/** Eine Person als vCard 3.0. `uid` z. B. die ID in Weile. */
export function personToVcard(p: PersonData, uid?: string): string {
  const lines: string[] = ['BEGIN:VCARD', 'VERSION:3.0'];
  let item = 0;
  const typed = (name: string, label: string, value: string, extraType?: string) => {
    const type = LABEL_TYPES[label.trim().toLowerCase()];
    const types = [extraType, type].filter(Boolean).join(',');
    if (label.trim() && !type) {
      item++;
      lines.push(`item${item}.${name}${extraType ? `;TYPE=${extraType}` : ''}:${value}`);
      lines.push(`item${item}.X-ABLabel:${escapeText(label.trim())}`);
    } else {
      lines.push(`${name}${types ? `;TYPE=${types}` : ''}:${value}`);
    }
  };
  lines.push(`N:${[p.lastName, p.firstName, '', p.prefix, ''].map(escapeText).join(';')}`);
  lines.push(`FN:${escapeText(displayName(p))}`);
  if (p.nickname) lines.push(`NICKNAME:${escapeText(p.nickname)}`);
  if (p.company || p.department) lines.push(`ORG:${[p.company, p.department].filter((x, i) => x || i === 0).map(escapeText).join(';')}`);
  if (p.jobTitle) lines.push(`TITLE:${escapeText(p.jobTitle)}`);
  p.emails.forEach((e) => typed('EMAIL', e.label, escapeText(e.value), 'INTERNET'));
  p.phones.forEach((ph) => typed('TEL', ph.label, escapeText(ph.value)));
  p.addresses.forEach((a) =>
    typed('ADR', a.label, ['', '', a.street, a.city, a.region, a.postalCode, a.country].map(escapeText).join(';')),
  );
  p.urls.forEach((u) => typed('URL', u.label, escapeText(u.value)));
  if (p.birthday.startsWith('--')) lines.push(`BDAY;X-APPLE-OMIT-YEAR=1604:1604${p.birthday.slice(1)}`);
  else if (p.birthday) lines.push(`BDAY:${p.birthday}`);
  if (p.note) lines.push(`NOTE:${escapeText(p.note)}`);
  if (uid) lines.push(`UID:${escapeText(uid)}`);
  lines.push('END:VCARD');
  return lines.map(fold).join('\r\n') + '\r\n';
}

/** Mehrere Personen in einer .vcf-Datei. */
export function peopleToVcards(people: (PersonData & { id?: string })[]): string {
  return people.map((p) => personToVcard(p, p.id)).join('');
}
