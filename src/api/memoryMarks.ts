// Marken der In-Memory-API: die sichtbaren Regeln des Kerns je Feld (docs/ARCHITECTURE.md 6.21a), ohne Versionsgraph.
// Jeder Schreibvorgang hat eine Nummer; jedes Feld merkt sich die letzte. Eine Marke sagt, welche Nummern jemand kennt.
import { fits } from '../lib/blockContent';
import { exactKey } from '../lib/blocks';
import type { BlockJson } from './types';

export type Fields = Record<string, unknown>;

/** Je Feld der letzte Schreibvorgang; `by`: das andere Gerät, von dem er kam. */
export type Stamps = Map<string, { at: number; by: string | null }>;

/** Alles bis `upTo` gesehen, dazu eigene Schreibvorgänge, neben denen Ungesehenes stehen kann. */
interface Mark {
  upTo: number;
  own: number[];
}

const write = (m: Mark): string => JSON.stringify([m.upTo, m.own]);

export function parseMark(heads: string | null): Mark {
  if (heads === null) return { upTo: 0, own: [] };
  try {
    const [upTo, own] = JSON.parse(heads) as [unknown, unknown];
    if (typeof upTo === 'number' && Array.isArray(own)) return { upTo, own: own as number[] };
  } catch {
    // unten
  }
  throw new Error('Ungültig: Angabe zum Ausgangsstand');
}

export const knows = (heads: string | null, at: number): boolean => {
  const m = parseMark(heads);
  return at <= m.upTo || m.own.includes(at);
};

/** Marke eines geladenen Stands. */
export const markOf = (stamps: Stamps | undefined): string => write({ upTo: Math.max(0, ...[...(stamps?.values() ?? [])].map((s) => s.at)), own: [] });

/** Dieselbe Marke, die auch den Schreibvorgang `at` kennt. */
export const withWrite = (heads: string | null, at: number): string => {
  const m = parseMark(heads);
  return write({ upTo: m.upTo, own: [...m.own, at] });
};

export const knowsAll = (heads: string | null, stamps: Stamps): boolean => [...stamps.values()].every((s) => knows(heads, s.at));

/** Felder eines Blocks (ohne Kinder), wie der Kern sie zusammenführt. */
export function blockFields(b: BlockJson): Fields {
  const props = Object.entries(b.props ?? {}).map(([k, v]) => [`props.${k}`, v]);
  return { type: b.type, content: b.content ?? undefined, ...Object.fromEntries(props) };
}

export function blockOf(id: string, f: Fields): BlockJson {
  const props = Object.entries(f).filter(([k, v]) => k.startsWith('props.') && v !== undefined);
  return { id, type: f.type as string, props: Object.fromEntries(props.map(([k, v]) => [k.slice(6), v])), content: f.content, children: [] };
}

/** Ort einer Karte: Der letzte gilt, ohne Frage (`fields::CARD_POSITION` im Kern). */
const CARD_POSITION = 'props.pos';
const FILE_PROPS = ['props.url', 'props.name', 'props.caption'];

/** Wie `fits_as` im Kern: Passt alles zur Art des Blocks, oder schrieb es jemand schon so (`authored`)? */
export function fitsAs(f: Fields, ...authored: Fields[]): boolean {
  if (typeof f.type !== 'string') return true;
  const file = f.type !== 'divider' && fits(f.type, null);
  if (fits(f.type, f.content) && (file || FILE_PROPS.every((k) => f[k] === undefined || f[k] === ''))) return true;
  return authored.some((a) => ['type', 'content', ...FILE_PROPS].every((k) => exactKey(a[k]) === exactKey(f[k])));
}

/** Felder, in denen `a` und `b` sich unterscheiden. */
export const changedFields = (a: Fields, b: Fields): string[] =>
  [...new Set([...Object.keys(a), ...Object.keys(b)])].filter((k) => exactKey(a[k]) !== exactKey(b[k]));

export function stamp(stamps: Stamps, keys: string[], at: number, by: string | null) {
  keys.forEach((k) => stamps.set(k, { at, by }));
}

/** Ein anderer Wert, der neben einer Eingabe wählbar bliebe. */
export interface Other {
  field: string;
  value: unknown;
  device: string | null;
}

/**
 * Trägt in `now` ein, was hier gegenüber `before` geändert wurde. Steht dort inzwischen anderes, das `heads` nicht
 * kennt, gilt die Eingabe, und der andere Wert kommt in `others`. Passt danach der Inhalt nicht zur Art des Blocks, gilt
 * die Eingabe ganz, und die andere Fassung steht ganz daneben.
 */
export function applyInput(now: Fields, stamps: Stamps, before: Fields, input: Fields, heads: string | null) {
  parseMark(heads); // eine unlesbare ist immer ein Fehler
  const next = { ...now };
  const others: Other[] = [];
  const written = changedFields(before, input).filter((k) => exactKey(now[k]) !== exactKey(input[k]));
  for (const k of written) {
    const last = stamps.get(k);
    const unseen = last !== undefined && !knows(heads, last.at);
    // Drüben geändert und zurückgenommen zählt auch; ein anderes Fenster hier nicht.
    if (k !== CARD_POSITION && unseen && (last.by !== null || exactKey(now[k]) !== exactKey(before[k]))) others.push({ field: k, value: now[k], device: last.by });
    next[k] = input[k];
  }
  if (!fitsAs(next, now, input)) {
    const differs = changedFields(now, input);
    const last = [...stamps.values()].filter((x) => !knows(heads, x.at)).sort((a, b) => b.at - a.at)[0];
    return { next: { ...input }, written: differs, others: last ? differs.map((field) => ({ field, value: now[field], device: last.by })) : [] };
  }
  return { next, written, others };
}

interface Place {
  parent: string | null;
  /** Geschwister davor, das nächste zuerst. */
  before: string[];
}

function places(blocks: BlockJson[], parent: string | null = null, out = new Map<string, Place>()): Map<string, Place> {
  blocks.forEach((b, i) => {
    const before = blocks.slice(0, i).map((x) => x.id);
    out.set(b.id, { parent, before: before.reverse() });
    places(b.children ?? [], b.id, out);
  });
  return out;
}

/** Baum aus `content` in der Reihenfolge von `order`; was dort fehlt, steht wie in `other` hinter seinem Vorgänger. */
export function arrange(content: Map<string, BlockJson>, order: BlockJson[], other: BlockJson[]): BlockJson[] {
  const placed = new Map<string, BlockJson>();
  const take = (bs: BlockJson[]): BlockJson[] =>
    bs.flatMap((b) => {
      const own = content.get(b.id);
      if (!own) return take(b.children ?? []);
      const block = { ...own, children: [] as BlockJson[] };
      placed.set(b.id, block);
      block.children = take(b.children ?? []);
      return [block];
    });
  const root = take(order);
  for (const [id, place] of places(other)) {
    const own = content.get(id);
    if (!own || placed.has(id)) continue;
    const parent = place.parent === null ? undefined : placed.get(place.parent);
    const siblings = parent?.children ?? root;
    const after = place.before.map((x) => siblings.findIndex((s) => s.id === x)).find((i) => i >= 0) ?? -1;
    const block = { ...own, children: [] };
    placed.set(id, block);
    siblings.splice(after + 1, 0, block);
  }
  return root;
}
