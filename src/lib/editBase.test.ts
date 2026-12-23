import type { BlockJson } from '../api/types';
import { adoptedOver, editBase, mergedBase, saveBase, savedBase } from './editBase';

const p = (id: string, text: string, children: BlockJson[] = []): BlockJson => ({ id, type: 'paragraph', props: {}, content: text, children });
const heads = (n: number, ...ids: string[]) => ({ meta: `m${n}`, structure: `s${n}`, blocks: Object.fromEntries(ids.map((id) => [id, `${id}${n}`])) });
const none = { created: [], updated: [], deleted: [], structureChanged: false };

describe('Ausgangsstand des Editors', () => {
  const base = editBase({ blocks: [p('a', 'eins', [p('b', 'zwei')])], heads: heads(1, 'a', 'b') });

  it('nennt nur Bearbeitetes, Entferntes und eine geänderte Reihenfolge', () => {
    expect(saveBase(base, [p('a', 'eins', [p('b', 'zwei')])])).toEqual({ meta: 'm1', edited: [], removed: [], structure: null });
    expect(saveBase(base, [p('a', 'neu'), p('c', 'drei')])).toEqual({
      meta: 'm1',
      edited: [
        { id: 'a', heads: 'a1', before: p('a', 'eins') },
        { id: 'c', heads: null, before: null },
      ],
      removed: [{ id: 'b', heads: 'b1', before: p('b', 'zwei') }],
      structure: 's1',
    });
  });

  it('ersetzt nach dem Speichern Marke und Inhalt nur zusammen', () => {
    const sent = [p('a', 'neu'), p('c', 'drei')];
    const next = savedBase(base, sent, saveBase(base, sent), { ...none, saved: { c: 'c2' } });
    // „a“ und die Reihenfolge fehlen im Ergebnis: Beide Paare bleiben, die Änderung geht wieder mit.
    expect(Object.fromEntries(next.pairs)).toEqual({
      a: { heads: 'a1', before: p('a', 'eins') },
      b: { heads: 'b1', before: null },
      c: { heads: 'c2', before: p('c', 'drei') },
    });
    expect(saveBase(next, sent)).toMatchObject({ edited: [{ id: 'a' }], removed: [], structure: 's1' });
    expect(saveBase(savedBase(base, sent, saveBase(base, sent), { ...none, savedStructure: 's2' }), sent).structure).toBeNull();
  });

  it('behaltene Blöcke behalten auch die Form der Bibliothek zu ihrem Paar', () => {
    const full = (b: BlockJson) => ({ ...b, props: { textColor: 'default' } });
    const start = editBase({ blocks: [full(p('a', 'eins')), full(p('b', 'zwei'))], raw: [p('a', 'eins'), p('b', 'zwei')], heads: heads(1, 'a', 'b') });
    const raw = [p('a', 'von dort'), p('b', 'auch')];
    const next = mergedBase(start, { blocks: raw.map(full), raw, heads: heads(2, 'a', 'b') }, new Set(['a']));
    expect(saveBase(next, [full(p('a', 'hier')), full(p('b', 'auch'))]).edited).toEqual([{ id: 'a', heads: 'a1', before: p('a', 'eins') }]);
    expect(Object.fromEntries(next.raw)).toEqual({ a: p('a', 'eins'), b: p('b', 'auch') });
  });

  it('übernimmt `merged` außer für Blöcke, an denen weitergeschrieben wurde', () => {
    const merged = { blocks: [p('a', 'von dort'), p('b', 'auch')], heads: heads(2, 'a', 'b') };
    const next = mergedBase(base, merged, new Set(['b']));
    expect(next.pairs.get('a')).toEqual({ heads: 'a2', before: p('a', 'von dort') });
    expect(next.pairs.get('b')).toEqual({ heads: 'b1', before: p('b', 'zwei') });
    expect([next.meta, next.structure]).toEqual(['m1', 's2']);
  });

  it('ein seit dem Senden gelöschter Block in `keep` geht mit seinem alten Paar als entfernt mit', () => {
    const merged = { blocks: [p('a', 'von dort'), p('b', 'auch')], heads: heads(2, 'a', 'b') };
    const next = mergedBase(base, merged, new Set(['b']));
    expect(saveBase(next, [p('a', 'von dort')]).removed).toEqual([{ id: 'b', heads: 'b1', before: p('b', 'zwei') }]);
  });

  it('nennt zu allem, was eine Übernahme änderte, die Marke davor', () => {
    const same = { ...heads(2, 'b', 'neu'), structure: 's1' };
    const next = mergedBase(base, { blocks: [p('b', 'zwei'), p('neu', 'drei')], heads: same });
    expect(adoptedOver(base, next)).toEqual({ blocks: { a: 'a1', b: 'b1', neu: null } });
    expect(adoptedOver(base, mergedBase(base, { blocks: [p('b', 'auch')], heads: heads(2, 'b') }, new Set(['a', 'b'])))).toEqual({ structure: 's1', blocks: {} });
    expect(adoptedOver(base, base)).toEqual({ blocks: {} });
  });
});
