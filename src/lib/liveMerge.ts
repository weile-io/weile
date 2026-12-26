// Wie der offene Editor einen zusammengeführten Stand übernimmt, ohne neu geladen zu werden. Reine Funktion; die
// Schritte wendet `editor/adopt.ts` an, die Paare für die nächste Speicherung bildet `editBase.ts`.
import type { BlockJson } from '../api/types';
import { blockKey, exactKey } from './blocks';
import type { EditBase } from './editBase';

/**
 * In dieser Reihenfolge anzuwenden. `remove` nimmt die Kinder mit, `insert` bringt sie mit, `update` lässt sie stehen.
 * Verschieben ist Entfernen und Einfügen. `replaceAll`: Kein Block der obersten Ebene bleibt an seiner Stelle;
 * `blocks` enthält dann auch, was hier bearbeitet wurde.
 */
export type Step =
  | { kind: 'update'; block: BlockJson }
  | { kind: 'remove'; id: string }
  | { kind: 'insert'; block: BlockJson; after: string | null; parent: string | null }
  | { kind: 'replaceAll'; blocks: BlockJson[] };

interface Spot {
  block: BlockJson;
  parent: string | null;
  siblings: BlockJson[];
  index: number;
}

function spots(blocks: BlockJson[], parent: string | null = null, out = new Map<string, Spot>()): Map<string, Spot> {
  blocks.forEach((block, index) => {
    out.set(block.id, { block, parent, siblings: blocks, index });
    spots(block.children ?? [], block.id, out);
  });
  return out;
}

const sameContent = (a: BlockJson, b: BlockJson) => a === b || blockKey(a) === blockKey(b);

/** Steht alles, was hier an `before` geändert wurde, auch in `merged`? */
function contains(merged: BlockJson, before: BlockJson, here: BlockJson): boolean {
  const same = (f: (b: BlockJson) => unknown) => [before, merged].some((b) => exactKey(f(b)) === exactKey(f(here)));
  const props = new Set([before, merged, here].flatMap((b) => Object.keys(b.props ?? {})));
  return same((b) => b.type) && same((b) => b.content ?? null) && [...props].every((k) => same((b) => b.props?.[k]));
}

/** Positionen einer längsten aufsteigenden Teilfolge: Was nicht dazugehört, wurde verschoben. */
function longestRise(values: number[]): Set<number> {
  const ends: number[] = []; // je Länge die Position mit dem kleinsten Ende
  const previous = values.map((v, i) => {
    let [lo, hi] = [0, ends.length];
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (values[ends[mid]] < v) lo = mid + 1;
      else hi = mid;
    }
    ends[lo] = i;
    return lo > 0 ? ends[lo - 1] : -1;
  });
  const out = new Set<number>();
  for (let i = ends.length ? ends[ends.length - 1] : -1; i >= 0; i = previous[i]) out.add(i);
  return out;
}

/** Blöcke aus `blocks` (Geschwister unter `parent`), die in `before` unter demselben Block in dieser Reihenfolge stehen. */
function inPlace(blocks: BlockJson[], parent: string | null, before: Map<string, Spot>): BlockJson[] {
  const common = blocks.filter((b) => before.get(b.id)?.parent === parent && before.has(b.id));
  const rise = longestRise(common.map((b) => before.get(b.id)!.index));
  return common.filter((_, i) => rise.has(i));
}

const isBlank = (blocks: BlockJson[]) =>
  blocks.length === 1 && blocks[0].type === 'paragraph' && !blocks[0].children?.length && Array.isArray(blocks[0].content) && !blocks[0].content.length;

/** `merged`, dazu alles, was hier seit `sent` neu ist, bearbeitet, verschoben oder gelöscht wurde. */
function target(sent: Map<string, Spot>, live: BlockJson[], here: Map<string, Spot>, merged: BlockJson[], kept: Set<string>): BlockJson[] {
  const there = spots(merged);
  // Diese Blöcke bestimmen ihren Platz selbst.
  const still = new Set<string>();
  const check = (blocks: BlockJson[], parent: string | null) => {
    inPlace(blocks, parent, sent).forEach((b) => there.has(b.id) && still.add(b.id));
    blocks.forEach((b) => check(b.children ?? [], b.id));
  };
  check(live, null);
  const own = [...here.keys()].filter((id) => !still.has(id) && (there.has(id) || kept.has(id)));

  const nodes = new Map<string, BlockJson>();
  const owns = new Set(own);
  const node = (b: BlockJson) => {
    const made: BlockJson = { ...(kept.has(b.id) ? here.get(b.id)!.block : b), children: [] };
    nodes.set(b.id, made);
    made.children = take(b.children ?? []);
    return made;
  };
  const take = (blocks: BlockJson[]): BlockJson[] =>
    blocks.flatMap((b) => {
      if (kept.has(b.id) && !here.has(b.id)) return take(b.children ?? []); // hier gelöscht
      const made = node(b);
      return owns.has(b.id) ? [] : [made];
    });
  const root = take(merged);

  const within = (b: BlockJson, id: string): boolean => b.id === id || b.children.some((c) => within(c, id));
  for (const id of own) {
    const made = nodes.get(id) ?? node({ ...here.get(id)!.block, children: [] });
    // Fehlt der Block darüber (oder steht er jetzt unter diesem), gilt dessen Platz.
    let at = here.get(id)!;
    while (at.parent !== null && (!nodes.has(at.parent) || within(made, at.parent))) at = here.get(at.parent)!;
    const siblings = at.parent === null ? root : nodes.get(at.parent)!.children;
    let after = -1;
    for (let i = at.index - 1; i >= 0 && after < 0; i--) after = siblings.findIndex((s) => s.id === at.siblings[i].id);
    siblings.splice(after + 1, 0, made);
  }
  return root;
}

/**
 * `sent`: der zuletzt gespeicherte (oder beim Laden gezeigte) Stand; `live`: was der Editor jetzt zeigt; `merged`: was die
 * Bibliothek danach hat. Alle drei so, wie BlockNote sie zeigt. `kept`: hier seit `sent` bearbeitete, neue und gelöschte
 * Blöcke; sie bleiben, wie sie hier sind, und behalten ihr Paar (`mergedBase`).
 *
 * `pairs` (`EditBase`), wenn `merged` nur geladen ist: Dann kann `sent` Ungespeichertes enthalten. Was vom Ausgangsinhalt
 * abweicht, bleibt immer, außer `merged` hat es auch. `null`: `merged` ist die Antwort auf die Speicherung von `sent` und
 * berücksichtigt alles darin.
 */
export function liveMerge(sent: BlockJson[], live: BlockJson[], merged: BlockJson[], pairs: EditBase['pairs'] | null): { steps: Step[]; kept: Set<string> } {
  const [was, here, there] = [spots(sent), spots(live), spots(merged)];
  // Der leere Absatz, den BlockNote für eine leere Notiz anlegt, ist keine Eingabe.
  const blank = isBlank(live);
  const kept = new Set<string>();
  here.forEach(({ block }, id) => {
    const before = was.get(id);
    if (!before || !sameContent(before.block, block)) return void kept.add(id);
    if (!pairs) return;
    const [base, theirs] = [pairs.get(id)?.before, there.get(id)?.block];
    if (base ? sameContent(base, block) : blank) return;
    if (!theirs || !(base ? contains(theirs, base, block) : sameContent(theirs, block))) kept.add(id);
  });
  was.forEach((_, id) => !here.has(id) && kept.add(id));
  pairs?.forEach(({ before }, id) => before && !here.has(id) && kept.add(id));

  const next = target(was, live, here, merged, kept);
  if (!next.length && (blank || !live.length)) return { steps: [], kept };

  const removes: Step[] = [];
  const updates: Step[] = [];
  const inserts: Step[] = [];
  const compare = (now: BlockJson[], then: BlockJson[], parent: string | null) => {
    const stay = new Set(inPlace(then, parent, here).map((b) => b.id));
    if (parent === null && !stay.size) return false;
    now.forEach((b) => !stay.has(b.id) && removes.push({ kind: 'remove', id: b.id }));
    then.forEach((b, i) => {
      if (!stay.has(b.id)) return void inserts.push({ kind: 'insert', block: b, after: i ? then[i - 1].id : null, parent });
      const shown = here.get(b.id)!.block;
      if (!kept.has(b.id) && !sameContent(shown, b)) updates.push({ kind: 'update', block: { ...b, children: [] } });
      compare(shown.children ?? [], b.children, b.id);
    });
    return true;
  };
  if (!compare(live, next, null)) return { steps: [{ kind: 'replaceAll', blocks: next }], kept };
  return { steps: [...removes, ...updates, ...inserts], kept };
}
