// Ein Canvas ist ein Dokument aus zwei Arten von Blöcken: Karten (`canvasCard`) mit Ort und Text oder einer Notiz, und
// Pfeile (`canvasEdge`) zwischen zwei Karten. Wie sie gespeichert und zusammengeführt werden: ARCHITECTURE.md 6.22.
import type { BlockJson } from '../api/types';
import type { Step } from './liveMerge';

export const CARD_TYPE = 'canvasCard';
export const EDGE_TYPE = 'canvasEdge';
/** Alle Karten sind gleich breit; die Höhe folgt dem Inhalt. */
export const CARD_WIDTH = 220;
/** Bis die Höhe gemessen ist. */
export const CARD_HEIGHT = 44;
/** Karten rasten in diesem Abstand ein: So stehen sie ohne Mühe gerade. */
export const GRID = 10;

export interface Point {
  x: number;
  y: number;
}
export interface Rect extends Point {
  w: number;
  h: number;
}
export interface Edge {
  id: string;
  from: string;
  to: string;
}

const snap = (n: number) => Math.round(n / GRID) * GRID || 0; // nicht −0

/** Der Ort einer Karte; was nicht zu lesen ist, steht im Ursprung. */
export function cardPosition(b: BlockJson): Point {
  const pos = (b.props?.pos ?? {}) as Partial<Point>;
  const [x, y] = [Number(pos.x), Number(pos.y)];
  return Number.isFinite(x) && Number.isFinite(y) ? { x, y } : { x: 0, y: 0 };
}

export const at = (b: BlockJson, { x, y }: Point): BlockJson => ({ ...b, props: { ...b.props, pos: { x: snap(x), y: snap(y) } } });

const newCard = (pos: Point, content: unknown[]): BlockJson => at({ id: crypto.randomUUID(), type: CARD_TYPE, props: {}, content, children: [] }, pos);
const textContent = (text: string) => (text ? [{ type: 'text', text, styles: {} }] : []);

export const textCard = (pos: Point, text = ''): BlockJson => newCard(pos, textContent(text));
export const noteCard = (pos: Point, documentId: string): BlockJson => newCard(pos, [{ type: 'docLink', props: { documentId } }]);
export const withText = (b: BlockJson, text: string): BlockJson => ({ ...b, content: textContent(text) });
export const newEdge = (from: string, to: string): BlockJson => ({ id: crypto.randomUUID(), type: EDGE_TYPE, props: { from, to }, content: null, children: [] });

type Inline = { type?: string; text?: string; styles?: object; props?: { documentId?: unknown } };
const inline = (b: BlockJson) => (Array.isArray(b.content) ? (b.content as Inline[]) : []);

/** Die Notiz einer Karte, die nichts anderes enthält. */
export function cardNote(b: BlockJson): string | null {
  const items = inline(b);
  const id = items.length === 1 && items[0].type === 'docLink' ? items[0].props?.documentId : null;
  return typeof id === 'string' && id ? id : null;
}

/** Der Text zum Bearbeiten; `null`, wenn die Karte mehr enthält als einfachen Text: Das ginge dabei verloren. */
export function cardText(b: BlockJson): string | null {
  const items = inline(b);
  return items.every((i) => i.type === 'text' && !Object.keys(i.styles ?? {}).length) ? items.map((i) => i.text ?? '').join('') : null;
}

export const isEmptyCard = (b: BlockJson): boolean => b.type === CARD_TYPE && cardText(b)?.trim() === '';

export const cardsOf = (blocks: BlockJson[]): BlockJson[] => blocks.filter((b) => b.type === CARD_TYPE);

/** Pfeile, deren beide Karten da sind: Wer hier eine Karte löscht, kennt den Pfeil vom anderen Gerät noch nicht. */
export function edgesOf(blocks: BlockJson[]): Edge[] {
  const cards = new Set(cardsOf(blocks).map((b) => b.id));
  return blocks
    .filter((b) => b.type === EDGE_TYPE)
    .map((b) => ({ id: b.id, from: String(b.props?.from ?? ''), to: String(b.props?.to ?? '') }))
    .filter((e) => e.from !== e.to && cards.has(e.from) && cards.has(e.to));
}

/** Eine Eingabe an einem Block; `null`: Davor bzw. danach gibt es ihn nicht. */
export interface Change {
  id: string;
  before: BlockJson | null;
  after: BlockJson | null;
  /** Seine Stelle, solange es ihn gibt (`null`: ans Ende). Weiter hinten heißt weiter oben. */
  index: number | null;
}

export function applyChanges(blocks: BlockJson[], changes: Change[]): BlockJson[] {
  const out = [...blocks];
  for (const { id, after, index } of changes) {
    const there = out.findIndex((b) => b.id === id);
    if (there >= 0) out.splice(there, 1, ...(after ? [after] : []));
    else if (after) out.splice(index ?? out.length, 0, after);
  }
  return out;
}

export const inverse = (changes: Change[]): Change[] => changes.map((c) => ({ ...c, before: c.after, after: c.before })).reverse();

/** Die Karte `id` und ihre Pfeile bzw. den Pfeil `id` löschen. */
export function removal(blocks: BlockJson[], id: string): Change[] {
  return blocks
    .map((b, index) => ({ id: b.id, before: b, after: null, index }))
    .filter(({ before: b }) => b.id === id || (b.type === EDGE_TYPE && (b.props?.from === id || b.props?.to === id)))
    .reverse(); // von hinten: Beim Zurücknehmen stimmen die Stellen dann wieder
}

/** Wendet an, was `liveMerge` ergab. */
export function withSteps(blocks: BlockJson[], steps: Step[]): BlockJson[] {
  const map = (bs: BlockJson[], id: string, f: (b: BlockJson) => BlockJson[]): BlockJson[] =>
    bs.flatMap((b) => (b.id === id ? f(b) : [b.children?.length ? { ...b, children: map(b.children, id, f) } : b]));
  const insert = (bs: BlockJson[], block: BlockJson, after: string | null) => {
    const i = after === null ? 0 : bs.findIndex((b) => b.id === after) + 1;
    return [...bs.slice(0, i), block, ...bs.slice(i)];
  };
  return steps.reduce((out, s) => {
    if (s.kind === 'replaceAll') return s.blocks;
    if (s.kind === 'update') return map(out, s.block.id, (b) => [{ ...s.block, children: b.children }]);
    if (s.kind === 'remove') return map(out, s.id, () => []);
    return s.parent === null ? insert(out, s.block, s.after) : map(out, s.parent, (b) => [{ ...b, children: insert(b.children ?? [], s.block, s.after) }]);
  }, blocks);
}

/** Der Rahmen um alle; `null`, wenn es keine gibt. */
export function bounds(rects: Rect[]): Rect | null {
  if (!rects.length) return null;
  const [x, y] = [Math.min(...rects.map((r) => r.x)), Math.min(...rects.map((r) => r.y))];
  return { x, y, w: Math.max(...rects.map((r) => r.x + r.w)) - x, h: Math.max(...rects.map((r) => r.y + r.h)) - y };
}

/** Eine freie Stelle für eine neue Karte: bei `p`, sonst schräg darunter. */
export function freeSpot(p: Point, taken: Point[]): Point {
  let spot = { x: snap(p.x), y: snap(p.y) };
  while (taken.some((t) => Math.abs(t.x - spot.x) < 2 * GRID && Math.abs(t.y - spot.y) < 2 * GRID)) spot = { x: spot.x + 3 * GRID, y: spot.y + 3 * GRID };
  return spot;
}

const HEAD = 9;

/** Pfeil von der Mitte einer Seite zur nächsten Seite der anderen Karte: Linie und Spitze als SVG-Pfade. */
export function arrow(a: Rect, b: Rect): { line: string; head: string } {
  const [dx, dy] = [b.x + b.w / 2 - (a.x + a.w / 2), b.y + b.h / 2 - (a.y + a.h / 2)];
  // Seitlich, wenn waagrecht mehr Platz zwischen den Karten ist als senkrecht.
  const sideways = Math.abs(dx) - (a.w + b.w) / 2 > Math.abs(dy) - (a.h + b.h) / 2;
  const [ux, uy] = sideways ? [Math.sign(dx) || 1, 0] : [0, Math.sign(dy) || 1];
  const side = (r: Rect, sign: number) => ({ x: r.x + r.w / 2 + (sign * ux * r.w) / 2, y: r.y + r.h / 2 + (sign * uy * r.h) / 2 });
  const [start, tip] = [side(a, 1), side(b, -1)];
  const end = { x: tip.x - ux * HEAD, y: tip.y - uy * HEAD };
  const bend = Math.max(20, Math.hypot(end.x - start.x, end.y - start.y) / 2.5);
  const p = (x: number, y: number) => `${Math.round(x * 10) / 10} ${Math.round(y * 10) / 10}`;
  return {
    line: `M${p(start.x, start.y)} C${p(start.x + ux * bend, start.y + uy * bend)} ${p(end.x - ux * bend, end.y - uy * bend)} ${p(end.x, end.y)}`,
    head: `M${p(tip.x, tip.y)} L${p(end.x + uy * 5, end.y + ux * 5)} L${p(end.x - uy * 5, end.y - ux * 5)} Z`,
  };
}
