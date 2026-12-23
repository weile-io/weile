// Ausgangsstand eines Editors für `saveDocument` (Regeln: `EditedBlock`, `SaveResult` und ARCHITECTURE 6.21a).
// Marke und `before` sind ein Paar; nur die Funktionen hier bilden und ersetzen Paare. Sie ändern nichts am Übergebenen.
import type { BlockJson, DocumentHeads, EditedBlock, MergedDocument, SaveBase, SaveResult } from '../api/types';
import { blockKey, structureKey } from './blocks';

/** Marke und Inhalt desselben Stands. `before: null`: Hier ist der Block gelöscht oder neu. */
export type Pair = Readonly<Pick<EditedBlock, 'heads' | 'before'>>;

export interface EditBase {
  readonly meta: string;
  /** Marke der Reihenfolge und die Reihenfolge dazu. */
  readonly structure: string;
  readonly order: string;
  readonly pairs: ReadonlyMap<string, Pair>;
}

function flat(blocks: BlockJson[], out = new Map<string, BlockJson>()): Map<string, BlockJson> {
  blocks.forEach((b) => {
    out.set(b.id, { ...b, children: [] });
    flat(b.children ?? [], out);
  });
  return out;
}

/** Aus dem Laden oder aus `merged`: `d.blocks` ist, was der Editor danach zeigt. */
export function editBase(d: { blocks: BlockJson[]; heads: DocumentHeads }): EditBase {
  const pairs = [...flat(d.blocks)].map(([id, before]): [string, Pair] => [id, { heads: d.heads.blocks[id] ?? null, before }]);
  return { meta: d.heads.meta, structure: d.heads.structure, order: structureKey(d.blocks), pairs: new Map(pairs) };
}

/** Was `saveDocument` mit `blocks` als `base` bekommt. */
export function saveBase(base: EditBase, blocks: BlockJson[]): SaveBase {
  const now = flat(blocks);
  const entry = (id: string): EditedBlock => ({ id, ...(base.pairs.get(id) ?? { heads: null, before: null }) });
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

/** Nach einer gelungenen Speicherung von `sent` mit `given`, wenn der Editor bei seinem Inhalt bleibt. */
export function savedBase(base: EditBase, sent: BlockJson[], given: SaveBase, result: SaveResult): EditBase {
  const now = flat(sent);
  const pairs = new Map(base.pairs);
  // Nennt `saved` einen gelöschten nicht, gab es ihn schon nicht mehr: Wieder eingefügt ist er eine neue Eingabe.
  given.removed.forEach((e) => pairs.set(e.id, { heads: e.heads, before: null }));
  // Auch Blöcke, die `given` nicht nannte.
  Object.entries(result.saved ?? {}).forEach(([id, heads]) => pairs.set(id, { heads, before: now.get(id) ?? null }));
  const order = result.savedStructure === undefined ? {} : { structure: result.savedStructure, order: structureKey(sent) };
  return { ...base, ...order, pairs };
}

/**
 * Nach `savedBase`, wenn der Editor `merged` übernimmt, außer den Blöcken `keep`: Sie wurden seit dem Senden
 * bearbeitet **oder gelöscht** und behalten Inhalt und Paar. Fehlt ein gelöschter in `keep`, muss der Editor ihn
 * wieder zeigen. `meta` bleibt; es gehört zum Titel.
 */
export function mergedBase(base: EditBase, merged: Pick<MergedDocument, 'blocks' | 'heads'>, keep: ReadonlySet<string> = new Set()): EditBase {
  const next = editBase(merged);
  const kept = [...base.pairs].filter(([id]) => keep.has(id));
  const pairs = [...next.pairs].filter(([id]) => !keep.has(id));
  return { ...next, meta: base.meta, pairs: new Map([...pairs, ...kept]) };
}
