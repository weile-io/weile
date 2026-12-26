import type { BlockJson } from '../api/types';
import { applyChanges, arrow, at, cardNote, cardPosition, cardText, edgesOf, freeSpot, inverse, newEdge, noteCard, removal, textCard, withSteps } from './canvas';

const ids = (blocks: BlockJson[]) => blocks.map((b) => b.id);
const card = (id: string, text = id): BlockJson => ({ ...textCard({ x: 0, y: 0 }, text), id });
const edge = (id: string, from: string, to: string): BlockJson => ({ ...newEdge(from, to), id });

describe('Karten und Pfeile', () => {
  it('ein Ort rastet ein, und ein unlesbarer ist der Ursprung', () => {
    expect(cardPosition(at(card('a'), { x: 104.6, y: -3 }))).toEqual({ x: 100, y: 0 });
    for (const pos of [undefined, null, 'x', { x: 1 }, { x: 'a', y: 2 }]) expect(cardPosition({ ...card('a'), props: { pos } })).toEqual({ x: 0, y: 0 });
  });

  it('nur einfacher Text lässt sich bearbeiten', () => {
    expect(cardText(card('a', 'eins\nzwei'))).toBe('eins\nzwei');
    expect(cardText({ ...card('a'), content: [{ type: 'text', text: 'fett', styles: { bold: true } }] })).toBeNull();
    const note = noteCard({ x: 0, y: 0 }, 'n1');
    expect([cardText(note), cardNote(note), cardNote(card('a'))]).toEqual([null, 'n1', null]);
  });

  it('ein Pfeil ohne eine seiner Karten zählt nicht', () => {
    expect(ids(edgesOf([card('a'), card('b'), edge('1', 'a', 'b'), edge('2', 'a', 'weg'), edge('3', 'a', 'a')]) as never)).toEqual(['1']);
  });

  it('Löschen nimmt die Pfeile mit, und das Zurücknehmen stellt alles an seine Stelle', () => {
    const before = [card('a'), edge('1', 'a', 'b'), card('b'), edge('2', 'c', 'b'), card('c'), edge('3', 'a', 'c')];
    const changes = removal(before, 'b');
    const after = applyChanges(before, changes);
    expect(ids(after)).toEqual(['a', 'c', '3']);
    expect(applyChanges(after, inverse(changes))).toEqual(before);
  });

  it('Eingespieltes ersetzt, entfernt und fügt ein', () => {
    const next = withSteps([card('a'), card('b')], [
      { kind: 'remove', id: 'a' },
      { kind: 'update', block: card('b', 'neu') },
      { kind: 'insert', block: card('c'), after: 'b', parent: null },
      { kind: 'insert', block: card('d'), after: null, parent: null },
    ]);
    expect(next.map((b) => [b.id, cardText(b)])).toEqual([['d', 'd'], ['b', 'neu'], ['c', 'c']]);
  });

  it('eine neue Karte liegt nicht genau auf einer anderen', () => {
    expect(freeSpot({ x: 2, y: 1 }, [{ x: 0, y: 0 }, { x: 30, y: 30 }])).toEqual({ x: 60, y: 60 });
  });

  it('ein Pfeil geht von Rand zu Rand', () => {
    const a = { x: 0, y: 0, w: 100, h: 40 };
    expect(arrow(a, { ...a, x: 300 })).toMatchObject({ line: expect.stringMatching(/^M100 20 /), head: expect.stringMatching(/^M300 20 /) });
    expect(arrow(a, { ...a, y: 200 })).toMatchObject({ line: expect.stringMatching(/^M50 40 /), head: expect.stringMatching(/^M50 200 /) });
    expect(arrow({ ...a, y: 200 }, a).head).toMatch(/^M50 40 /);
  });
});
