import type { BlockJson, DocumentMeta, Person, WeileApi } from '../api/types';
import { extractBlocks } from './blocks';
import { fold } from './people';

/**
 * Nicht verlinkte Erwähnungen: Personen, deren Name im Text steht, ohne dass sie mit `@` erwähnt
 * sind. Gesucht wird
 * - der volle Name („Anna Berger“, ohne Titel wie „Dr.“), Groß-/Kleinschreibung egal,
 * - der Spitzname aus den Kontaktdaten (ab 3 Zeichen), Groß-/Kleinschreibung egal,
 * - der Vorname allein (ab 3 Zeichen, genau so geschrieben), aber nur, wenn ihn keine andere
 *   Person trägt – das ist ein schwächerer Treffer und wird als solcher gezeigt.
 * Treffer zählen nur innerhalb eines Textstücks (nicht über Formatierungsgrenzen hinweg), nicht
 * in Links und nicht in Codeblöcken. Tabellenzellen werden durchsucht.
 */

/** Setting: je Dokument die Personen, deren Vorschlag „nicht verknüpft“ ausgeblendet wurde. */
export const HIDDEN_UNLINKED_SETTING = 'unlinkedHidden';
export type HiddenMap = Record<string, string[]>;

export interface NamePattern {
  personId: string;
  /** Wie der Name gesucht wird, z. B. „Anna Berger“ oder „Anna“. */
  label: string;
  /** Nur der Vorname: schwächerer Treffer. */
  weak: boolean;
  regex: RegExp;
}

export interface UnlinkedMention {
  person: Person;
  /** Block mit dem ersten Treffer. */
  blockId: string;
  /** Der gefundene Text, so wie er im Dokument steht. */
  found: string;
  weak: boolean;
  /** Treffer im ganzen Dokument (alle Schreibweisen dieser Person). */
  count: number;
  pattern: NamePattern;
}

const MIN_SINGLE = 3;
const escape = (s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
const words = (s: string) => s.split(/\s+/).filter(Boolean);

function wordRegex(name: string, ignoreCase: boolean): RegExp {
  const body = words(name).map(escape).join('\\s+');
  return new RegExp(`(?<![\\p{L}\\p{N}_])${body}(?![\\p{L}\\p{N}_])`, ignoreCase ? 'iu' : 'u');
}

/** Suchmuster aller Personen, stärkste zuerst. */
export function namePatterns(people: Person[]): NamePattern[] {
  const firstCount = new Map<string, number>();
  for (const p of people) {
    const f = fold(p.firstName.trim());
    if (f) firstCount.set(f, (firstCount.get(f) ?? 0) + 1);
  }
  const strong: NamePattern[] = [];
  const weak: NamePattern[] = [];
  for (const p of people) {
    const first = words(p.firstName).join(' ');
    const last = words(p.lastName).join(' ');
    const nick = words(p.nickname).join(' ');
    const seen = new Set<string>();
    const add = (list: NamePattern[], label: string, isWeak: boolean, ignoreCase: boolean) => {
      const key = fold(label);
      if (seen.has(key)) return;
      seen.add(key);
      list.push({ personId: p.id, label, weak: isWeak, regex: wordRegex(label, ignoreCase) });
    };
    if (first && last) add(strong, `${first} ${last}`, false, true);
    if (nick.length >= MIN_SINGLE) add(strong, nick, false, true);
    if (first.length >= MIN_SINGLE && firstCount.get(fold(first)) === 1) add(weak, first, true, false);
  }
  // Längere Namen zuerst, damit „Anna Maria Berger“ vor „Anna Berger“ geprüft wird.
  strong.sort((a, b) => b.label.length - a.label.length);
  return [...strong, ...weak];
}

type Inline = Record<string, unknown>;

/** Inhalte eines Blocks, in denen Text stehen kann: Inline-Inhalt oder die Zellen einer Tabelle. */
function inlineLists(block: BlockJson): Inline[][] {
  if (block.type === 'codeBlock') return [];
  const c = block.content as unknown;
  if (Array.isArray(c)) return [c as Inline[]];
  const rows = (c as { rows?: { cells?: unknown[] }[] } | undefined)?.rows;
  if (!Array.isArray(rows)) return [];
  const out: Inline[][] = [];
  for (const r of rows)
    for (const cell of r.cells ?? []) {
      if (Array.isArray(cell)) out.push(cell as Inline[]);
      else if (cell && Array.isArray((cell as { content?: unknown }).content)) out.push((cell as { content: Inline[] }).content);
    }
  return out;
}

const texts = (list: Inline[]) => list.filter((i) => i.type === 'text' && typeof i.text === 'string').map((i) => i.text as string);

function allBlocks(blocks: BlockJson[]): BlockJson[] {
  const out: BlockJson[] = [];
  const visit = (bs: BlockJson[]) =>
    bs.forEach((b) => {
      out.push(b);
      visit(b.children ?? []);
    });
  visit(blocks);
  return out;
}

/**
 * Personen, deren Name im Dokument vorkommt, die aber nicht erwähnt sind (`mentioned`). Eine
 * Erwähnung je Dokument genügt Weile für die Verknüpfung; wer schon erwähnt ist, fehlt hier.
 */
export function findUnlinked(blocks: BlockJson[], people: Person[], mentioned: Set<string>, hidden: Set<string> = new Set()): UnlinkedMention[] {
  const byId = new Map(people.map((p) => [p.id, p]));
  const flat = allBlocks(blocks).map((b) => ({ id: b.id, texts: inlineLists(b).flatMap(texts) }));
  const result = new Map<string, UnlinkedMention>();
  // Schon von einem längeren Namen belegte Stellen zählen für kürzere nicht noch einmal.
  const taken: { block: string; text: number; from: number; to: number }[] = [];
  for (const pattern of namePatterns(people)) {
    // Auch Namen schon erwähnter Personen belegen ihre Stelle (kein Vornamen-Treffer darin).
    const skip = mentioned.has(pattern.personId) || hidden.has(pattern.personId);
    const g = new RegExp(pattern.regex.source, pattern.regex.flags + 'g');
    for (const b of flat)
      b.texts.forEach((s, ti) => {
        for (const m of s.matchAll(g)) {
          const from = m.index ?? 0;
          const to = from + m[0].length;
          if (taken.some((x) => x.block === b.id && x.text === ti && from < x.to && to > x.from)) continue;
          taken.push({ block: b.id, text: ti, from, to });
          if (skip) continue;
          const prev = result.get(pattern.personId);
          if (prev) prev.count += 1;
          else result.set(pattern.personId, { person: byId.get(pattern.personId)!, blockId: b.id, found: m[0], weak: pattern.weak, count: 1, pattern });
        }
      });
  }
  // Starke Treffer zuerst, dann nach Häufigkeit.
  return [...result.values()].sort((a, b) => Number(a.weak) - Number(b.weak) || b.count - a.count || a.person.displayName.localeCompare(b.person.displayName));
}

/** Ersetzt den ersten Treffer in einer Inline-Liste durch eine Erwähnung; `null` ohne Treffer. */
function linkInList(list: Inline[], regex: RegExp, personId: string): Inline[] | null {
  for (let i = 0; i < list.length; i++) {
    const item = list[i];
    if (item.type !== 'text' || typeof item.text !== 'string') continue;
    const m = regex.exec(item.text);
    if (!m) continue;
    const before = item.text.slice(0, m.index);
    const after = item.text.slice(m.index + m[0].length);
    const parts: Inline[] = [];
    if (before) parts.push({ ...item, text: before });
    parts.push({ type: 'personMention', props: { personId } });
    if (after) parts.push({ ...item, text: after });
    return [...list.slice(0, i), ...parts, ...list.slice(i + 1)];
  }
  return null;
}

/**
 * Neuer Inhalt eines Blocks, in dem der erste Treffer von `pattern` eine Erwähnung ist; `null`,
 * wenn der Name dort (nicht mehr) vorkommt. Funktioniert für Inline-Inhalt und Tabellen.
 */
export function linkFirst(content: unknown, pattern: Pick<NamePattern, 'regex' | 'personId'>): unknown | null {
  if (Array.isArray(content)) return linkInList(content as Inline[], pattern.regex, pattern.personId);
  const table = content as { rows?: { cells?: unknown[] }[] } | undefined;
  if (!table || !Array.isArray(table.rows)) return null;
  for (let r = 0; r < table.rows.length; r++) {
    const cells = table.rows[r].cells ?? [];
    for (let c = 0; c < cells.length; c++) {
      const cell = cells[c];
      const isList = Array.isArray(cell);
      const list = isList ? (cell as Inline[]) : (cell as { content?: Inline[] })?.content;
      if (!Array.isArray(list)) continue;
      const linked = linkInList(list, pattern.regex, pattern.personId);
      if (!linked) continue;
      const newCell = isList ? linked : { ...(cell as object), content: linked };
      const rows = table.rows.map((row, ri) => (ri === r ? { ...row, cells: cells.map((x, ci) => (ci === c ? newCell : x)) } : row));
      return { ...table, rows };
    }
  }
  return null;
}

export interface UnlinkedDocument {
  doc: DocumentMeta;
  found: string;
  weak: boolean;
  count: number;
}

/** Höchstens so viele Suchtreffer werden geöffnet und geprüft. */
export const UNLINKED_DOCUMENT_LIMIT = 40;

/**
 * Für die Personenseite: Dokumente, in denen der Name der Person steht, die sie aber nicht
 * erwähnen. Die Volltextsuche liefert Kandidaten (Wörter als Präfix), die dann mit denselben
 * Regeln wie in der Seitenleiste geprüft werden; neueste Ankerzeit zuerst.
 */
export async function findUnlinkedDocuments(api: WeileApi, personId: string, limit = UNLINKED_DOCUMENT_LIMIT): Promise<UnlinkedDocument[]> {
  const [all, hidden] = await Promise.all([api.listPeople(), api.getSetting<HiddenMap>(HIDDEN_UNLINKED_SETTING).catch(() => null)]);
  const patterns = namePatterns(all).filter((p) => p.personId === personId);
  if (!patterns.length) return [];
  const hits = new Map<string, DocumentMeta>();
  for (const p of patterns) for (const h of await api.search(p.label)) hits.set(h.id, h);
  const candidates = [...hits.values()].sort((a, b) => b.anchorAt - a.anchorAt).slice(0, limit);
  const out: UnlinkedDocument[] = [];
  for (const meta of candidates) {
    if (hidden?.[meta.id]?.includes(personId)) continue;
    const d = await api.getDocument(meta.id);
    const mentioned = new Set(extractBlocks(d.blocks).people);
    if (mentioned.has(personId)) continue;
    const u = findUnlinked(d.blocks, all, mentioned).find((x) => x.person.id === personId);
    if (u) out.push({ doc: meta, found: u.found, weak: u.weak, count: u.count });
  }
  return out;
}
