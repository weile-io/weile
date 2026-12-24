// Ausgangsstand eines Editors für `saveDocument` (Regeln: `EditedBlock`, `SaveResult` und ARCHITECTURE 6.21a).
// Marke und `before` sind ein Paar; nur die Funktionen hier bilden und ersetzen Paare. Sie ändern nichts am Übergebenen.
import type { AdoptedOver, BlockJson, DocumentHeads, EditedBlock, MergedDocument, SaveBase, SaveResult } from '../api/types';
import { blockKey, exactKey, structureKey } from './blocks';

/** Marke und Inhalt desselben Stands. `before: null`: Hier ist der Block gelöscht oder neu. */
export type Pair = Readonly<Pick<EditedBlock, 'heads' | 'before'>>;

export interface EditBase {
  readonly meta: string;
  /** Marke der Reihenfolge und die Reihenfolge dazu. */
  readonly structure: string;
  readonly order: string;
  readonly pairs: ReadonlyMap<string, Pair>;
  /**
   * Zu `before` die Form der Bibliothek, wo sie anders ist: BlockNote ergänzt beim Zeigen Vorgaben. Gesendet wird sie, sonst
   * käme von jeder Speicherung etwas zurück.
   */
  readonly raw: ReadonlyMap<string, BlockJson>;
}

/** Ein Block aus dem Editor in der Form der Bibliothek: Nur was hier geändert wurde, kommt vom Editor. */
function rawOf(base: EditBase, b: BlockJson): BlockJson {
  const [before, raw] = [base.pairs.get(b.id)?.before, base.raw.get(b.id)];
  if (!before || !raw) return b;
  const same = (x: unknown, y: unknown) => exactKey(x) === exactKey(y);
  const [then, now, props] = [before.props ?? {}, b.props ?? {}, { ...raw.props }] as Record<string, unknown>[];
  for (const key of new Set([...Object.keys(then), ...Object.keys(now)])) {
    if (same(then[key], now[key])) continue;
    if (key in now) props[key] = now[key];
    else delete props[key];
  }
  // Gezeigt wird vielleicht nur sein Text (`editor/loadable`): Art und Inhalt gehen erst zusammen in die Bibliothek, wenn hier
  // eines davon geändert wurde.
  const untouched = same([before.type, before.content], [b.type, b.content]);
  const content = untouched || (raw.type === before.type && same(before.content, b.content)) ? raw.content : b.content;
  return { ...raw, type: untouched ? raw.type : b.type, props, content, children: b.children };
}

/** Was `saveDocument` bekommt, wenn der Editor `blocks` zeigt. */
export function toSend(base: EditBase, blocks: BlockJson[]): BlockJson[] {
  if (!base.raw.size) return blocks;
  return blocks.map((b) => ({ ...rawOf(base, b), children: toSend(base, b.children ?? []) }));
}

function flat(blocks: BlockJson[], out = new Map<string, BlockJson>()): Map<string, BlockJson> {
  blocks.forEach((b) => {
    out.set(b.id, { ...b, children: [] });
    flat(b.children ?? [], out);
  });
  return out;
}

/** Aus dem Laden oder aus `merged`: `d.blocks` ist, was der Editor danach zeigt, `d.raw` dasselbe, wie es die Bibliothek hat. */
export function editBase(d: { blocks: BlockJson[]; raw?: BlockJson[]; heads: DocumentHeads }): EditBase {
  const shown = flat(d.blocks);
  const raw = [...flat(d.raw ?? [])].filter(([id, b]) => shown.has(id) && blockKey(shown.get(id)!) !== blockKey(b));
  const pairs = [...shown].map(([id, before]): [string, Pair] => [id, { heads: d.heads.blocks[id] ?? null, before }]);
  return { meta: d.heads.meta, structure: d.heads.structure, order: structureKey(d.blocks), pairs: new Map(pairs), raw: new Map(raw) };
}

/** Was `saveDocument` mit `toSend(base, blocks)` als `base` bekommt. */
export function saveBase(base: EditBase, blocks: BlockJson[]): SaveBase {
  const now = flat(blocks);
  const entry = (id: string): EditedBlock => {
    const { heads, before } = base.pairs.get(id) ?? { heads: null, before: null };
    return { id, heads, before: before && (base.raw.get(id) ?? before) };
  };
  const edited = [...now].filter(([id, b]) => {
    const before = base.pairs.get(id)?.before;
    return !before || blockKey(before) !== blockKey(b);
  });
  const removed = [...base.pairs].filter(([id, p]) => p.before && !now.has(id));
  return {
    meta: base.meta,
    edited: edited.map(([id]) => entry(id)),
    removed: removed.map(([id]) => entry(id)),
    structure: structureKey(blocks) === base.order ? null : base.structure,
  };
}

/** Nach einer gelungenen Speicherung mit `given`, als der Editor `sent` zeigte, wenn er bei seinem Inhalt bleibt. */
export function savedBase(base: EditBase, sent: BlockJson[], given: SaveBase, result: SaveResult): EditBase {
  const now = flat(sent);
  const [pairs, raw] = [new Map(base.pairs), new Map(base.raw)];
  // Nennt `saved` einen gelöschten nicht, gab es ihn schon nicht mehr: Wieder eingefügt ist er eine neue Eingabe.
  given.removed.forEach((e) => pairs.set(e.id, { heads: e.heads, before: null }));
  // Auch Blöcke, die `given` nicht nannte.
  Object.entries(result.saved ?? {}).forEach(([id, heads]) => {
    const before = now.get(id) ?? null;
    if (before && raw.has(id)) raw.set(id, rawOf(base, before));
    pairs.set(id, { heads, before });
  });
  const order = result.savedStructure === undefined ? {} : { structure: result.savedStructure, order: structureKey(sent) };
  return { ...base, ...order, pairs, raw };
}

/**
 * Nach `savedBase`, wenn der Editor `merged` übernimmt, außer den Blöcken `keep`: Sie wurden seit dem Senden
 * bearbeitet **oder gelöscht** und behalten Inhalt und Paar. Fehlt ein gelöschter in `keep`, muss der Editor ihn
 * wieder zeigen. `meta` bleibt; es gehört zum Titel.
 */
export function mergedBase(base: EditBase, merged: Pick<MergedDocument, 'blocks' | 'heads'> & { raw?: BlockJson[] }, keep: ReadonlySet<string> = new Set()): EditBase {
  const next = editBase(merged);
  const mix = <T,>(theirs: ReadonlyMap<string, T>, own: ReadonlyMap<string, T>) =>
    new Map([...[...theirs].filter(([id]) => !keep.has(id)), ...[...own].filter(([id]) => keep.has(id))]);
  return { ...next, meta: base.meta, pairs: mix(next.pairs, base.pairs), raw: mix(next.raw, base.raw) };
}

/** Marken aus `before` zu allem, was in `after` eine andere hat, für `syncAdoptedFrom`. Der Titel gehört nicht dazu. */
export function adoptedOver(before: EditBase, after: EditBase): AdoptedOver {
  const blocks: AdoptedOver['blocks'] = {};
  for (const id of new Set([...before.pairs.keys(), ...after.pairs.keys()])) {
    const old = before.pairs.get(id)?.heads ?? null;
    if (old !== (after.pairs.get(id)?.heads ?? null)) blocks[id] = old;
  }
  return { ...(before.structure !== after.structure && { structure: before.structure }), blocks };
}
