// Oberflächensprache (F24). Die deutschen Texte im Code sind zugleich die Schlüssel (wie bei
// gettext): `t('Einstellungen')` liefert auf Englisch den Eintrag aus `en.ts`, sonst den Schlüssel.
// Platzhalter: `t('{n} Aufgaben', { n: 3 })`. Ein Test (i18n.test.ts) prüft, dass jeder Text, der
// im Code an `t()` geht, eine englische Übersetzung hat.

import { createElement, Fragment, useSyncExternalStore, type ReactNode } from 'react';
import { en } from './en';

export type Lang = 'de' | 'en';
/** Gespeicherte Wahl: der Systemsprache folgen oder fest. */
export type LangChoice = 'system' | Lang;

/** Deutsch für deutschsprachige Systeme (de, de-AT, de-CH …), sonst Englisch. */
export function resolveLang(choice: LangChoice, systemLocale: string): Lang {
  if (choice !== 'system') return choice;
  return systemLocale.toLowerCase().startsWith('de') ? 'de' : 'en';
}

let lang: Lang = 'de';
let formatLocale = 'de-DE';
const listeners = new Set<() => void>();

export function getLang(): Lang {
  return lang;
}

/**
 * Setzt die Sprache. `systemLocale` bestimmt bei Englisch das Datumsformat (en-US: „Dec 6“,
 * en-GB: „6 Dec“); ist das System weder deutsch noch englisch, gilt en-GB.
 */
export function setLang(next: Lang, systemLocale = ''): void {
  lang = next;
  formatLocale = next === 'de' ? 'de-DE' : /^en\b/i.test(systemLocale) ? systemLocale : 'en-GB';
  if (typeof document !== 'undefined') document.documentElement.lang = next;
  for (const l of listeners) l();
}

/** Locale für `toLocaleDateString` usw. */
export function dateLocale(): string {
  return formatLocale;
}

export function onLangChange(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** Für die Wurzelkomponenten: rendert bei einem Sprachwechsel neu. */
export function useLang(): Lang {
  return useSyncExternalStore(onLangChange, getLang);
}

export type Params = Record<string, string | number>;

export function t(key: string, params?: Params): string {
  const text = lang === 'en' ? (en[key] ?? key) : key;
  if (!params) return text;
  return text.replace(/\{(\w+)\}/g, (m, name: string) => (name in params ? String(params[name]) : m));
}

/** Einzahl oder Mehrzahl; `n` steht als `{n}` zur Verfügung. */
export function tn(n: number, one: string, many: string, params?: Params): string {
  return t(n === 1 ? one : many, { n, ...params });
}

/**
 * Wie `t`, aber Platzhalter dürfen Elemente sein:
 * `tj('Ordner {dir} öffnen', { dir: <code>{path}</code> })`.
 */
export function tj(key: string, parts: Record<string, ReactNode>): ReactNode[] {
  const text = lang === 'en' ? (en[key] ?? key) : key;
  return text.split(/(\{\w+\})/).map((piece, i) => {
    const name = /^\{(\w+)\}$/.exec(piece)?.[1];
    return name !== undefined && name in parts ? createElement(Fragment, { key: i }, parts[name]) : piece;
  });
}
