// Der echte Editor: Ein Block, dessen Inhalt nicht zu seiner Art passt, hält keine Notiz mehr auf, und nur das Öffnen
// schreibt nichts.
import { act, cleanup, fireEvent, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createMemoryApi } from '../api/memory';
import type { BlockJson } from '../api/types';
import { clearLost, flushAll } from '../lib/pendingSaves';
import { editorIn, foreign, note, openNote, p, pass, stubLayout, type MemoryApi } from '../test/editor';
import { exportAll } from './exportAll';

const text = (s: string) => [{ type: 'text', text: s, styles: {} }];
const broken = (id: string, s = 'Brot'): BlockJson => ({ id, type: 'table', props: { textColor: 'default' }, content: text(s), children: [] });

let api: MemoryApi;
beforeEach(() => {
  vi.useFakeTimers();
  stubLayout();
  api = createMemoryApi();
});
afterEach(async () => {
  cleanup();
  await pass(100);
  clearLost();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});
const stored = async (id: string) => (await api.getDocument(id)).blocks;

describe('Nicht darstellbarer Block', () => {
  it('beim Öffnen steht sein Text da, geschrieben wird nichts', async () => {
    const id = await note(api, [broken('a'), p('b')]);
    const save = vi.spyOn(api, 'saveDocument');
    const { editor, errors, unmount } = await openNote(api, id);
    expect(editor().bn.getBlock('a')).toMatchObject({ type: 'paragraph', content: text('Brot') });
    await pass(3000);
    unmount();
    await flushAll();
    expect(save).not.toHaveBeenCalled();
    expect(errors).toEqual([]);
  });

  it('wer daneben schreibt, lässt ihn in Ruhe; wer darin schreibt, macht einen Absatz daraus', async () => {
    const id = await note(api, [broken('a'), p('b')]);
    const e = (await openNote(api, id)).editor();
    e.cursor('b');
    e.type('!');
    await pass(3000);
    expect((await stored(id)).map((b) => [b.type, b.content])).toEqual([['table', text('Brot')], ['paragraph', text('b!')]]);
    e.cursor('a');
    e.type(' und Butter');
    await pass(3000);
    expect((await stored(id))[0]).toMatchObject({ type: 'paragraph', content: text('Brot und Butter') });
  });

  it('kommt er in die offene Notiz, erscheint er ebenso, und Getipptes bleibt', async () => {
    const id = await note(api, [p('a'), p('b')]);
    const { editor, errors } = await openNote(api, id);
    const e = editor();
    e.cursor('b');
    e.type('!');
    await foreign(api, id, (bs) => [broken('a', 'von dort'), bs[1], broken('c')]);
    await pass(3000);
    expect(e.blocks().map((b) => [b.id, b.type, b.content])).toEqual([
      ['a', 'paragraph', text('von dort')],
      ['b', 'paragraph', text('b!')],
      ['c', 'paragraph', text('Brot')],
    ]);
    expect(errors).toEqual([]);
    expect((await stored(id)).map((b) => b.type)).toEqual(['table', 'paragraph', 'table']);
  });

  it('hängt ihn ein KI-Agent an die offene Notiz an, erscheint sein Text', async () => {
    let append = (_: { id: string; blocks: BlockJson[] }) => {};
    api.onBlocksAppended = (handler) => ((append = handler), () => {});
    const id = await note(api, [p('a')]);
    const e = (await openNote(api, id)).editor();
    act(() => append({ id, blocks: [broken('neu')] }));
    await pass(3000);
    expect(e.text('neu')).toBe('Brot');
  });

  it('auch in der Historie', async () => {
    const id = await note(api, [broken('a'), p('b')]);
    const { errors } = await openNote(api, id);
    fireEvent.click(screen.getByRole('button', { name: 'Historie' }));
    await pass(200);
    expect(editorIn().text('a')).toBe('Brot');
    expect(errors).toEqual([]);
  });

  it('auch im Export', async () => {
    await note(api, [broken('a'), { ...broken('b', 'Butter'), type: 'image' }]);
    await exportAll(api, Date.now());
    expect(api.exports[0].files[0].markdown).toMatch(/Brot\s+Butter/);
  });

  it('steht er in einem Konflikt zur Wahl, zeigt der Dialog den Text', async () => {
    const id = await note(api, [p('a', 'Brot'), p('b')]);
    const { heads, blocks } = await api.getDocument(id);
    api.testing.foreignEdit(id, [broken('a', 'Käse'), blocks[1]], 'Laptop');
    await api.saveDocument(id, [p('a', 'Butter'), blocks[1]], { meta: heads.meta, edited: [{ id: 'a', heads: heads.blocks.a, before: blocks[0] }], removed: [], structure: null });
    const { editor } = await openNote(api, id);
    fireEvent.click(screen.getByRole('button', { name: /^Ansehen/ }));
    await pass(200);
    expect(screen.getByRole('dialog').textContent).toContain('Käse');
    expect(editor().text('a')).toBe('Butter');
  });
});
