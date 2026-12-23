import type { LabeledValue, PersonData, PostalAddress } from '../api/types';
import { getLang, t } from '../i18n';

export function emptyPerson(): PersonData {
  return {
    prefix: '',
    firstName: '',
    lastName: '',
    nickname: '',
    company: '',
    department: '',
    jobTitle: '',
    emails: [],
    phones: [],
    addresses: [],
    urls: [],
    birthday: '',
    note: '',
  };
}

/** Fehlende Felder mit Leerwerten auffüllen (z. B. nach vCard-Import oder aus älteren Daten). */
export function completePerson(d: Partial<PersonData>): PersonData {
  return { ...emptyPerson(), ...d };
}

const collapse = (s: string) => s.split(/\s+/).filter(Boolean).join(' ');

/** Wie `people::fold` im Rust-Kern: klein, Umlaute/Akzente auf Grundbuchstaben, ß → ss. */
export function fold(s: string): string {
  return s
    .toLowerCase()
    .replace(/ß/g, 'ss')
    .normalize('NFD')
    .replace(/[̀-ͯ]/g, '')
    .replace(/ø/g, 'o');
}

/** Wie `people::display_name` im Rust-Kern. */
export function displayName(d: PersonData): string {
  if (d.firstName.trim() || d.lastName.trim()) return collapse(`${d.prefix} ${d.firstName} ${d.lastName}`);
  return [d.nickname, d.company, ...d.emails.map((e) => e.value)].map((s) => s.trim()).find(Boolean) ?? t('Ohne Namen');
}

/** „Firma · Abteilung · Position“ ohne leere Teile. */
export function personSubtitle(d: Pick<PersonData, 'company' | 'department' | 'jobTitle'>): string {
  return [d.company, d.department, d.jobTitle].map((s) => s.trim()).filter(Boolean).join(' · ');
}

/** „Anna Maria Müller“ → Vorname „Anna Maria“, Nachname „Müller“ (für „Neue Person“ im @-Menü). */
export function splitName(full: string): Pick<PersonData, 'firstName' | 'lastName'> {
  const parts = collapse(full).split(' ').filter(Boolean);
  if (parts.length <= 1) return { firstName: parts[0] ?? '', lastName: '' };
  return { firstName: parts.slice(0, -1).join(' '), lastName: parts[parts.length - 1] };
}

function daysInMonth(year: number | null, month: number): number {
  if (month === 2) return year === null || (year % 4 === 0 && (year % 100 !== 0 || year % 400 === 0)) ? 29 : 28;
  return [4, 6, 9, 11].includes(month) ? 30 : 31;
}

const two = (n: number) => String(n).padStart(2, '0');

/**
 * Geburtstag aus deutscher Eingabe: „6.12.1980“, „06.12.80“, „6.12.“ (ohne Jahr), „1980-12-06“, „--12-06“.
 * Ergebnis `'JJJJ-MM-TT'`, `'--MM-TT'` oder `''` (leer); `null`, wenn ungültig.
 */
export function parseBirthday(raw: string, thisYear = new Date().getFullYear()): string | null {
  const s = raw.trim();
  if (!s) return '';
  let y: number | null = null;
  let m: number;
  let d: number;
  const iso = s.match(/^(\d{4}|-)-(\d{2})-(\d{2})$/);
  const de = s.match(/^(\d{1,2})\.(\d{1,2})\.(\d{2}|\d{4})?$/);
  if (iso) {
    y = iso[1] === '-' ? null : Number(iso[1]);
    m = Number(iso[2]);
    d = Number(iso[3]);
  } else if (de) {
    d = Number(de[1]);
    m = Number(de[2]);
    // Zweistellige Jahre: 20JJ, solange das nicht in der Zukunft liegt, sonst 19JJ.
    if (de[3]) y = de[3].length === 2 ? (2000 + Number(de[3]) > thisYear ? 1900 : 2000) + Number(de[3]) : Number(de[3]);
  } else {
    return null;
  }
  if (m < 1 || m > 12 || d < 1 || d > daysInMonth(y, m)) return null;
  return `${y === null ? '-' : y}-${two(m)}-${two(d)}`;
}

/** `'1980-12-06'` → „6.12.1980“, `'--12-06'` → „6.12.“; auf Englisch bleibt es bei ISO 8601. */
export function formatBirthday(b: string): string {
  const m = b.match(/^(\d{4}|-)-(\d{2})-(\d{2})$/);
  if (!m || getLang() === 'en') return b;
  return `${Number(m[3])}.${Number(m[2])}.${m[1] === '-' ? '' : m[1]}`;
}

const FIELD_LABELS: [keyof PersonData, string][] = [
  ['prefix', 'Anrede/Titel'],
  ['firstName', 'Vorname'],
  ['lastName', 'Nachname'],
  ['nickname', 'Spitzname'],
  ['company', 'Firma'],
  ['department', 'Abteilung'],
  ['jobTitle', 'Position'],
  ['emails', 'E-Mail'],
  ['phones', 'Telefon'],
  ['addresses', 'Adresse'],
  ['urls', 'Web'],
  ['birthday', 'Geburtstag'],
  ['note', 'Notiz'],
];

/** Bezeichnung eines Felds wie im Formular (`objectKind: 'person'`, `target` eines Konflikts). */
export const personFieldLabel = (field: string): string => t(FIELD_LABELS.find(([f]) => f === field)?.[1] ?? field);

/** Wie `field_text` im Kern: ein Feld als Text, bei Listen eine Zeile je Eintrag. */
export function fieldText(value: unknown): string {
  if (!Array.isArray(value)) return typeof value === 'string' ? value : '';
  const line = (row: Record<string, string | undefined>) => {
    const values = ['value', 'street', 'postalCode', 'city', 'region', 'country'].map((k) => row[k]).filter(Boolean).join(', ');
    return row.label ? `${row.label}: ${values}` : values;
  };
  return value.map(line).join('\n');
}

/** Textfelder, deren alte und neue Werte im Verlauf direkt gezeigt werden. */
export const SCALAR: (keyof PersonData)[] = ['prefix', 'firstName', 'lastName', 'nickname', 'company', 'department', 'jobTitle', 'birthday'];

export interface FieldChange {
  field: keyof PersonData;
  label: string;
  /** Nur bei einfachen Textfeldern. */
  from?: string;
  to?: string;
}

/** Was sich zwischen zwei Fassungen geändert hat, in Formular-Reihenfolge. */
export function diffPerson(before: PersonData, after: PersonData): FieldChange[] {
  return FIELD_LABELS.filter(([f]) => JSON.stringify(before[f]) !== JSON.stringify(after[f])).map(([field, label]) =>
    SCALAR.includes(field)
      ? {
          field,
          label,
          from: field === 'birthday' ? formatBirthday(String(before[field])) : String(before[field]),
          to: field === 'birthday' ? formatBirthday(String(after[field])) : String(after[field]),
        }
      : { field, label },
  );
}

/** Wie `people::normalize` im Rust-Kern (für die In-Memory-API). Wirft bei ungültigem Geburtstag. */
export function normalizePerson(d: PersonData): PersonData {
  const tr = (s: string) => (s ?? '').trim();
  const values = (v: LabeledValue[]) => v.map((x) => ({ label: tr(x.label), value: tr(x.value) })).filter((x) => x.value);
  const birthday = tr(d.birthday);
  if (birthday && parseBirthday(birthday) !== birthday) throw new Error(t('Ungültig: Geburtstag „{value}“', { value: birthday }));
  const addr = (a: PostalAddress): PostalAddress => ({
    label: tr(a.label),
    street: tr(a.street),
    postalCode: tr(a.postalCode),
    city: tr(a.city),
    region: tr(a.region),
    country: tr(a.country),
  });
  return {
    prefix: tr(d.prefix),
    firstName: tr(d.firstName),
    lastName: tr(d.lastName),
    nickname: tr(d.nickname),
    company: tr(d.company),
    department: tr(d.department),
    jobTitle: tr(d.jobTitle),
    emails: values(d.emails),
    phones: values(d.phones),
    addresses: d.addresses.map(addr).filter((a) => a.street || a.postalCode || a.city || a.region || a.country),
    urls: values(d.urls),
    birthday,
    note: tr(d.note),
  };
}

/** Nur die bearbeitbaren Felder (ohne id, displayName, Zeiten). */
export function personData(p: PersonData): PersonData {
  const out = emptyPerson();
  (Object.keys(out) as (keyof PersonData)[]).forEach((k) => {
    (out as unknown as Record<string, unknown>)[k] = structuredClone(p[k]);
  });
  return out;
}

/** Text, in dem die Personensuche sucht (wie `search_text` im Rust-Kern). */
export function searchText(d: PersonData): string {
  const parts = [d.prefix, d.firstName, d.lastName, d.nickname, d.company, d.department, d.jobTitle, ...d.emails.map((e) => e.value), ...d.phones.map((p) => p.value), ...d.addresses.map((a) => a.city)];
  const digits = d.phones.map((p) => p.value.replace(/\D/g, '')).filter(Boolean);
  return [fold(collapse(parts.join(' '))), ...digits].join(' ');
}

/** Sortierschlüssel wie im Rust-Kern: Nachname, Vorname, Anzeigename. */
export function sortKey(d: PersonData): string {
  return fold(`${d.lastName.trim()}\u001f${d.firstName.trim()}\u001f${displayName(d)}`);
}
