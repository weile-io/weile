import { describe, expect, it } from 'vitest';
import type { BlockJson } from '../api/types';
import { random } from '../test/random';
import { blockKey, structureKey } from './blocks';
import { editBase } from './editBase';
import { liveMerge, type Step } from './liveMerge';

/** `b('a', 'Text', b('b'))`: Absatz mit Kindern; ohne Text steht die ID darin. */
const b = (id: string, text: string | BlockJson = id, ...children: BlockJson[]): BlockJson =>
  typeof text === 'string' ? { id, type: 'paragraph', props: {}, content: text ? [{ type: 'text', text, styles: {} }] : [], children } : b(id, id, text, ...children);
const copy = (blocks: BlockJson[]) => JSON.parse(JSON.stringify(blocks)) as BlockJson[];

interface Spot {
  block: BlockJson;
  siblings: BlockJson[];
}
function find(blocks: BlockJson[], id: string): Spot | null {
  for (const block of blocks) {
    const hit = block.id === id ? { block, siblings: blocks } : find(block.children, id);
    if (hit) return hit;
  }
  return null;
}
const ids = (blocks: BlockJson[]): string[] => blocks.flatMap((x) => [x.id, ...ids(x.children)]);

/** Wendet die Schritte an wie der Editor; wirft, wenn einer nicht geht. */
function apply(live: BlockJson[], steps: Step[]): BlockJson[] {
  let out = copy(live);
  for (const s of steps) {
    if (s.kind === 'replaceAll') out = copy(s.blocks);
    else if (s.kind === 'update') {
      const at = find(out, s.block.id)!.block;
      Object.assign(at, copy([s.block])[0], { children: at.children });
    } else if (s.kind === 'remove') {
      const at = find(out, s.id)!;
      at.siblings.splice(at.siblings.indexOf(at.block), 1);
    } else {
      const siblings = s.parent === null ? out : find(out, s.parent)!.block.children;
      const after = s.after === null ? -1 : siblings.findIndex((x) => x.id === s.after);
      if (s.after !== null && after < 0) throw new Error(`Vorgänger ${s.after} fehlt`);
      siblings.splice(after + 1, 0, copy([s.block])[0]);
    }
  }
  return out;
}
const pairs = (blocks: BlockJson[]) => editBase({ blocks, heads: { meta: '', structure: '', blocks: {} } }).pairs;
/** `known`: der Ausgangsinhalt der Paare. */
const run = (sent: BlockJson[], live: BlockJson[], merged: BlockJson[], known = sent) => {
  const { steps, kept } = liveMerge(sent, live, merged, pairs(known));
  return { steps, kept: [...kept].sort(), result: apply(live, steps) };
};

describe('liveMerge', () => {
  const sent = [b('a'), b('b'), b('c')];

  it('nichts geändert: keine Schritte', () => {
    expect(run(sent, copy(sent), copy(sent))).toMatchObject({ steps: [], kept: [] });
    const typed = [b('a', 'hier'), b('b'), b('c')];
    expect(run(sent, typed, copy(sent))).toMatchObject({ steps: [], kept: ['a'] });
  });

  it('noch nicht gespeichert, obwohl `sent` es schon enthält: bleibt', () => {
    const live = [b('a', 'hier'), b('neu'), b('c')];
    expect(run(live, live, [b('a', 'dort'), b('b', 'dort'), b('c', 'dort')], sent)).toMatchObject({ kept: ['a', 'b', 'neu'], result: [b('a', 'hier'), b('neu'), b('c', 'dort')] });
  });

  it('dort steht schon dasselbe: Das Übrige von dort kommt an', () => {
    const props = (x: BlockJson, p: Record<string, unknown>) => ({ ...x, props: p });
    const there = [props(b('a', 'hier'), { checked: true }), b('b'), b('c')];
    const live = [b('a', 'hier'), b('b'), b('c')];
    expect(run(live, live, there, sent)).toMatchObject({ kept: [], result: there });
    expect(run(live, live, [props(b('a', 'dort'), { checked: true }), b('b'), b('c')], sent)).toMatchObject({ kept: ['a'], result: live });
    expect(run([b('neu')], [b('neu')], [b('neu')], [])).toMatchObject({ kept: [], steps: [] });
  });

  it('leerer Absatz einer leeren Notiz: weicht dem Fremden', () => {
    expect(run([b('leer', '')], [b('leer', '')], [b('x')], [])).toMatchObject({ kept: [], result: [b('x')] });
  });

  it('fremder Block vorn, in der Mitte und eingerückt: nur eingefügt', () => {
    expect(run(sent, sent, [b('x'), ...sent]).steps).toEqual([{ kind: 'insert', block: b('x'), after: null, parent: null }]);
    expect(run(sent, sent, [b('a'), b('x', b('y')), b('b'), b('c')]).steps).toEqual([{ kind: 'insert', block: b('x', b('y')), after: 'a', parent: null }]);
    expect(run(sent, sent, [b('a', b('x'), b('y')), b('b'), b('c')]).steps).toEqual([
      { kind: 'insert', block: b('x'), after: null, parent: 'a' },
      { kind: 'insert', block: b('y'), after: 'x', parent: 'a' },
    ]);
  });

  it('fremde Änderung und Löschung: nur diese Blöcke, Kinder bleiben unberührt', () => {
    const nested = [b('a', b('k')), b('b'), b('c')];
    expect(run(nested, nested, [b('a', 'dort', b('k')), b('c')]).steps).toEqual([
      { kind: 'remove', id: 'b' },
      { kind: 'update', block: { ...b('a', 'dort'), children: [] } },
    ]);
  });

  it('hier bearbeitet: bleibt, auch wenn er drüben geändert oder gelöscht ist', () => {
    const live = [b('a'), b('b', 'hier'), b('c')];
    expect(run(sent, live, [b('a'), b('b', 'dort'), b('c', 'neu')])).toMatchObject({ kept: ['b'], result: [b('a'), b('b', 'hier'), b('c', 'neu')] });
    expect(run(sent, live, [b('a'), b('c')])).toMatchObject({ steps: [], kept: ['b'] });
  });

  it('hier neu: bleibt an seiner Stelle, auch unter einem drüben gelöschten Block', () => {
    const live = [b('a'), b('n'), b('b'), b('c')];
    expect(run(sent, live, [b('x'), b('a'), b('y'), b('b'), b('c')])).toMatchObject({ kept: ['n'], result: [b('x'), b('a'), b('n'), b('y'), b('b'), b('c')] });
    expect(run(sent, [b('a'), b('b', b('n')), b('c')], [b('a'), b('c')])).toMatchObject({ kept: ['n'], result: [b('a'), b('n'), b('c')] });
  });

  it('hier gelöscht: gehört zu den eigenen und kommt nicht zurück; fremde Kinder rücken auf', () => {
    expect(run(sent, [b('a'), b('c')], [b('a'), b('b', 'dort', b('x')), b('c')])).toMatchObject({ kept: ['b'], result: [b('a'), b('x'), b('c')] });
  });

  it('Reihenfolge und Einrückung von drüben: nur die verschobenen Blöcke', () => {
    expect(run(sent, sent, [b('c'), b('a'), b('b')]).steps).toEqual([
      { kind: 'remove', id: 'c' },
      { kind: 'insert', block: b('c'), after: null, parent: null },
    ]);
    expect(run(sent, sent, [b('a', b('b')), b('c')]).result).toEqual([b('a', b('b')), b('c')]);
    const typed = [b('a'), b('b', 'hier'), b('c')];
    expect(run(sent, typed, [b('c'), b('a', b('b'))]).result).toEqual([b('c'), b('a', b('b', 'hier'))]);
  });

  it('beide verschieben: Was hier verschoben wurde, bleibt hier; der Rest kommt von drüben', () => {
    const four = [b('a'), b('b'), b('c'), b('d')];
    expect(ids(run(four, [b('b'), b('a'), b('c'), b('d')], [b('a'), b('b'), b('d'), b('c')]).result)).toEqual(['b', 'a', 'd', 'c']);
    // Hier a unter b, dort b unter a.
    const { result } = run([b('a'), b('b')], [b('b', b('a'))], [b('a', b('b'))]);
    expect(ids(result).sort()).toEqual(['a', 'b']);
  });

  it('bleibt kein Block der obersten Ebene stehen: alles auf einmal', () => {
    expect(run([b('leer', '')], [b('leer', '')], [b('x')]).steps).toEqual([{ kind: 'replaceAll', blocks: [b('x')] }]);
    expect(run([b('a')], [b('a')], []).steps).toEqual([{ kind: 'replaceAll', blocks: [] }]);
    // Der leere Absatz einer leeren Notiz steht nur im Editor.
    expect(run([b('leer', '')], [b('leer', '')], []).steps).toEqual([]);
  });
});

function mutate(blocks: BlockJson[], r: ReturnType<typeof random>, tag: string, times: number): BlockJson[] {
  const out = copy(blocks);
  for (let i = 0; i < times; i++) {
    const all = ids(out);
    const spot = all.length ? find(out, all[r.below(all.length)])! : null;
    const kind = r.below(4);
    const put = (x: BlockJson) => {
      const rest = ids(out);
      const at = r.below(4) === 0 || !rest.length ? null : find(out, rest[r.below(rest.length)])!;
      if (!at) out.splice(r.below(out.length + 1), 0, x);
      else if (r.below(3) === 0) at.block.children.splice(r.below(at.block.children.length + 1), 0, x);
      else at.siblings.splice(at.siblings.indexOf(at.block) + r.below(2), 0, x);
    };
    if (kind === 0 || !spot) put(b(`${tag}${i}`));
    else if (kind === 1) spot.block.content = b('', `${tag} ${i}`).content;
    else {
      spot.siblings.splice(spot.siblings.indexOf(spot.block), 1);
      if (kind === 2) put(spot.block);
    }
  }
  return out;
}

it('zufällig: eigene Eingaben bleiben, Fremdes kommt an, danach ist nichts mehr zu tun', () => {
  const start = [b('a', b('b'), b('c', b('d'))), b('e'), b('f', b('g')), b('h')];
  for (let seed = 1; seed <= 4000; seed++) {
    const r = random(seed);
    const live = mutate(start, r, 'hier', r.below(5));
    const merged = mutate(start, r, 'dort', r.below(5));
    const { steps, kept } = liveMerge(start, live, merged, pairs(start));
    const result = apply(live, steps);
    const why = `Seed ${seed}`;
    const [was, here, there, now] = [start, live, merged, result].map((x) => new Map(ids(x).map((id) => [id, blockKey(find(x, id)!.block)])));
    expect(new Set(ids(result)).size, why).toBe(ids(result).length);
    here.forEach((key, id) => {
      const mine = was.get(id) !== key;
      expect(kept.has(id), why).toBe(mine);
      if (mine) expect(now.get(id), why).toBe(key);
      else expect(now.get(id), why).toBe(there.get(id));
    });
    was.forEach((_, id) => !here.has(id) && expect([kept.has(id), now.has(id)], why).toEqual([true, false]));
    there.forEach((key, id) => !here.has(id) && !was.has(id) && expect(now.get(id), why).toBe(key));
    // Hier nichts umgeordnet: Die Reihenfolge ist die von drüben, und umgekehrt.
    if (structureKey(live) === structureKey(start) && ids(live).every((id) => !kept.has(id) || there.has(id))) {
      expect(structureKey(result), why).toBe(structureKey(merged));
      expect(liveMerge(result, result, merged, pairs(result)).steps.filter((s) => s.kind !== 'update'), why).toEqual([]);
    }
    if (structureKey(merged) === structureKey(start)) expect(structureKey(result), why).toBe(structureKey(live));
  }
});
