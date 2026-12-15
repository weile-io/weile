import { en } from './en';
import { getLang, resolveLang, setLang, t, tj, tn } from '.';

/** Alle Quelltexte unter src (ohne Tests), über Vite eingelesen. */
const SOURCES = import.meta.glob<string>(['../**/*.ts', '../**/*.tsx', '!../**/*.test.ts', '!../**/*.test.tsx'], {
  query: '?raw',
  import: 'default',
  eager: true,
});

const literal = String.raw`'((?:[^'\\]|\\.)*)'`;
const unescape = (s: string) => s.replace(/\\(.)/g, '$1');

/** Texte, die im Code wörtlich an `t`, `tn` oder `tj` gehen. */
function keysInCode(): Map<string, string> {
  const keys = new Map<string, string>();
  const patterns = [
    new RegExp(String.raw`\b(?:t|tj)\(\s*` + literal, 'g'),
    new RegExp(String.raw`\btn\([^,]+,\s*` + literal + String.raw`,\s*` + literal, 'g'),
  ];
  for (const [file, raw] of Object.entries(SOURCES)) {
    // Kommentare (Beispiele in der Doku) nicht mitzählen.
    const text = raw.replace(/^\s*(\/\/|\*|\/\*\*).*$/gm, '');
    for (const re of patterns)
      for (const m of text.matchAll(re)) for (const k of m.slice(1)) if (k !== undefined) keys.set(unescape(k), file);
  }
  return keys;
}

const placeholders = (s: string) => [...s.matchAll(/\{(\w+)\}/g)].map((m) => m[1]).sort();

describe('Übersetzungen (F24)', () => {
  it('jeder Text im Code hat eine englische Fassung', () => {
    const keys = keysInCode();
    expect(keys.size).toBeGreaterThan(300); // die Suche findet überhaupt etwas
    const missing = [...keys].filter(([k]) => !(k in en)).map(([k, file]) => `${k}  (${file})`);
    expect(missing).toEqual([]);
  });

  it('englische Fassungen haben dieselben Platzhalter', () => {
    const wrong = Object.entries(en).filter(([k, v]) => placeholders(k).join() !== placeholders(v).join());
    expect(wrong).toEqual([]);
  });

  it('keine leeren Übersetzungen', () => {
    expect(Object.entries(en).filter(([, v]) => !v.trim())).toEqual([]);
  });
});

describe('Sprache wählen', () => {
  afterEach(() => setLang('de'));

  it.each([
    ['system', 'de-DE', 'de'],
    ['system', 'de-AT', 'de'],
    ['system', 'DE', 'de'],
    ['system', 'en-US', 'en'],
    ['system', 'fr-FR', 'en'],
    ['system', '', 'en'],
    ['de', 'en-US', 'de'],
    ['en', 'de-DE', 'en'],
  ] as const)('%s auf %s → %s', (choice, system, lang) => {
    expect(resolveLang(choice, system)).toBe(lang);
  });

  it('t, tn und tj', () => {
    expect(t('Einstellungen')).toBe('Einstellungen');
    expect(tn(2, '1 Treffer', '{n} Treffer')).toBe('2 Treffer');
    setLang('en', 'en-US');
    expect(getLang()).toBe('en');
    expect(document.documentElement.lang).toBe('en');
    expect(t('Einstellungen')).toBe('Settings');
    expect(t('Gehe zu {day}', { day: 'Monday' })).toBe('Go to Monday');
    expect(tn(1, '1 Treffer', '{n} Treffer')).toBe('1 result');
    expect(tn(3, '1 Treffer', '{n} Treffer')).toBe('3 results');
    expect(t('Gibt es nicht')).toBe('Gibt es nicht'); // fehlt: deutscher Text
    expect(t('{a} und {b}', { a: 1 })).toBe('1 und {b}'); // fehlender Wert bleibt stehen
    const parts = tj('Vom Umzug liegt noch die alte Bibliothek unter {dir}.', { dir: 'X' });
    expect(parts.map((p) => (typeof p === 'string' ? p : '<el>')).join('')).toBe('The old library from the move is still at <el>.');
  });
});
