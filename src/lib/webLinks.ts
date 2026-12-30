// Gespeicherte Links (Block `bookmark`): Adressen erkennen, Titel und Beschreibung aus einer geholten Seite lesen und
// eintragen. Geholt wird nur, wenn hier jemand eine Adresse einfügt oder „Neu abrufen“ wählt (ARCHITECTURE.md 6.23).
import { useLayoutEffect, useSyncExternalStore } from 'react';
import type { BlockJson, LinkEdit, WeileApi } from '../api/types';
import { t } from '../i18n';
import { BOOKMARK_TYPE, linkProps } from './blocks';
import { fold } from './people';

export interface LinkInfo {
  title: string;
  description: string;
}

const MAX_TITLE = 300;
const MAX_DESCRIPTION = 500;

function parse(url: string): URL | null {
  try {
    return new URL(url);
  } catch {
    return null;
  }
}

/** Der Text, wenn er als Ganzes eine Webadresse ist. `bare`: auch ohne `https://` davor, das kommt dann dazu. */
export function webUrl(text: string, bare = false): string | null {
  let url = text.trim();
  if (!url || /\s/.test(url)) return null;
  if (bare && /^(?:[\p{L}\d-]+\.)+\p{L}{2,}(?::\d+)?(?:[/?#]|$)/u.test(url)) url = `https://${url}`;
  const u = /^https?:\/\//i.test(url) ? parse(url) : null;
  return u?.hostname && !u.username && !u.password ? url : null;
}

/** Zeigen beide auf dieselbe Adresse? Groß und klein im Rechnernamen und ein fehlender `/` am Ende davon zählen nicht. */
export const sameUrl = (a: string, b: string) => a === b || (parse(a)?.href ?? a) === (parse(b)?.href ?? b);

/** „heise.de“ zu `https://www.heise.de/…`; was keine Adresse ist, bleibt, wie es ist. */
export const siteOf = (url: string) => (parse(url)?.hostname || url).replace(/^www\./, '');

/** Die Adresse, wie sie zu lesen ist: ohne `https://` und ohne `/` am Ende. */
export const bareUrl = (url: string) => url.replace(/^https?:\/\//i, '').replace(/\/$/, '');

export const bookmarkBlock = (url: string): BlockJson => ({
  id: globalThis.crypto?.randomUUID?.() ?? `l-${Date.now()}-${Math.random().toString(16).slice(2)}`,
  type: BOOKMARK_TYPE,
  props: { url, title: '', description: '', tags: '' },
  children: [],
});

/** Der Link als gewöhnlicher Text: verlinkter Titel, dahinter Beschreibung und Tags („In Text umwandeln“, Export). */
export function bookmarkInline(props: Record<string, unknown> | undefined): unknown[] {
  const { url, title, description, tags } = linkProps(props);
  const text = (s: string) => ({ type: 'text', text: s, styles: {} });
  const name = webUrl(url) ? { type: 'link', href: url, content: [text(title || url)] } : text(title || url);
  return [name, ...(description ? [text(` – ${description}`)] : []), ...tags.flatMap((x) => [text(' '), { type: 'tag', props: { name: x } }])];
}

// ------------------------------------------------------------------------------------------- Seite lesen

/** Eine Zeile ohne Steuerzeichen, höchstens `max` Zeichen. */
function tidy(text: string | null | undefined, max: number): string {
  const line = (text ?? '')
    .replace(/[\p{Cc}\u200b\u200e\u200f\u202a-\u202e\u2066-\u2069\ufeff]/gu, ' ')
    .replace(/\s+/g, ' ')
    .trim();
  const letters = [...line];
  return letters.length > max ? `${letters.slice(0, max - 1).join('').trimEnd()}…` : line;
}

const SIGN_IN = /(^|[/._-])(log-?in|sign-?in|anmelden|consent|captcha)([/._-]|$)/i;

/** Nennt der Titel nur den Dienst („X“, „Amazon.de“, „ - YouTube“), sagt er über die Seite nichts. */
function onlyTheService(title: string, site: string, u: URL): boolean {
  if (u.pathname === '/' && !u.search) return false;
  const plain = (s: string) => fold(s).replace(/^[\s\-–—|·]+|[\s\-–—|·]+$/g, '');
  const host = siteOf(u.href);
  return [site, host, ...host.split('.').slice(0, -1)].some((name) => name && plain(name) === plain(title));
}

/**
 * Titel und Beschreibung aus dem Kopf einer Seite. `asked`: die gewünschte Adresse, `url`: wo sie nach Weiterleitungen
 * lag. `DOMParser` führt nichts aus und lädt nichts nach.
 */
export function pageInfo(html: string, url: string, asked = url): LinkInfo {
  const u = parse(url);
  const place = (x: URL | null) => (x ? `${x.hostname}${x.pathname}` : '');
  if (!u || (SIGN_IN.test(place(u)) && !SIGN_IN.test(place(parse(asked))))) return { title: '', description: '' };
  const page = new DOMParser().parseFromString(html, 'text/html');
  const meta = new Map<string, string>();
  page.querySelectorAll('meta[content]').forEach((m) => {
    const name = (m.getAttribute('property') ?? m.getAttribute('name') ?? '').trim().toLowerCase();
    const value = m.getAttribute('content') ?? '';
    if (name && value.trim() && !meta.has(name)) meta.set(name, value);
  });
  const site = tidy(meta.get('og:site_name'), MAX_TITLE);
  const titles = [meta.get('og:title'), page.querySelector('head > title')?.textContent, meta.get('twitter:title')].map((x) => tidy(x, MAX_TITLE));
  const title = titles.find((x) => x && !onlyTheService(x, site, u)) ?? '';
  const description = tidy(meta.get('og:description') ?? meta.get('description') ?? meta.get('twitter:description'), MAX_DESCRIPTION);
  // Ohne Titel gehört auch die Beschreibung meist zum Dienst und nicht zur Seite.
  return { title, description: title && description !== title ? description : '' };
}

// ------------------------------------------------------------------------------------------- Abrufen

/** Verbindung der Karten im Editor zur Schnittstelle, je Fenster gesetzt. */
export const linkHost: { api: WeileApi | null } = { api: null };

export function useLinkHost(api: WeileApi): void {
  useLayoutEffect(() => {
    linkHost.api = api;
  }, [api]);
}

/** `loading`: wird gerade geholt; sonst, warum es misslang. Gilt nur für dieses Fenster und wird nicht gespeichert. */
export type Lookup = { loading: true } | { loading: false; why: string };

const lookups = new Map<string, Lookup>();
const listeners = new Set<() => void>();
function put(blockId: string, state: Lookup | null) {
  if (state) lookups.set(blockId, state);
  else lookups.delete(blockId);
  listeners.forEach((l) => l());
}

export function useLookup(blockId: string): Lookup | undefined {
  return useSyncExternalStore(
    (l) => {
      listeners.add(l);
      return () => listeners.delete(l);
    },
    () => lookups.get(blockId),
  );
}

/** Holt die Angaben zu einem Link. `null`: Es gibt keine, oder inzwischen wurde neu abgerufen. */
export async function lookUp(api: Pick<WeileApi, 'fetchPage'>, blockId: string, url: string): Promise<LinkInfo | null> {
  const mine: Lookup = { loading: true };
  put(blockId, mine);
  let info: LinkInfo | null = null;
  let why = '';
  try {
    const page = await api.fetchPage(url);
    info = pageInfo(page.html, page.url, url);
    if (!info.title) why = t('Die Seite nennt keinen Titel.');
  } catch (e) {
    why = String(e);
  }
  if (lookups.get(blockId) !== mine) return null;
  put(blockId, why ? { loading: false, why } : null);
  return why ? null : info;
}

/** Was eine Seite nicht nennt, bleibt. Tags kommen nie von der Seite. */
export const found = ({ title, description }: LinkInfo): LinkEdit => (description ? { title, description } : { title });

/**
 * Holt die Angaben und trägt sie ein. Was inzwischen jemand selbst eingetragen hat, bleibt, außer mit `overwrite`
 * („Neu abrufen“).
 */
export async function fillLink(api: WeileApi, at: { documentId: string; blockId: string; url: string }, overwrite = false): Promise<void> {
  const info = await lookUp(api, at.blockId, at.url);
  if (info) await enterInfo(api, at, info, overwrite);
}

export async function enterInfo(api: WeileApi, at: { documentId: string; blockId: string }, info: LinkInfo, overwrite: boolean): Promise<void> {
  const now = (await api.listLinks()).find((l) => l.documentId === at.documentId && l.blockId === at.blockId);
  if (!now || (!overwrite && (now.title || now.description))) return;
  await api.editLink(at.documentId, at.blockId, found(info));
}
