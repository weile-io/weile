// Der echte Editor in jsdom: Was von einem anderen Gerät kommt, erscheint, ohne dass hier etwas verloren geht.
import { act, cleanup, fireEvent } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createMemoryApi } from '../api/memory';
import type { BlockJson, SaveBase, SaveResult } from '../api/types';
import { clearLost, markSaved, saveState, unsavedTexts } from '../lib/pendingSaves';
import { foreign, note, openNote, p, pass, setText, stubLayout, task, textOf, type MemoryApi } from '../test/editor';

let api: MemoryApi;
let saves: { blocks: BlockJson[]; base?: SaveBase }[];

beforeEach(() => {
  vi.useFakeTimers();
  stubLayout();
  api = createMemoryApi();
  saves = [];
  const save = api.saveDocument;
  api.saveDocument = (id, blocks, base) => {
    saves.push({ blocks, base });
    return save(id, blocks, base);
  };
});
afterEach(async () => {
  cleanup();
  await pass(100);
  clearLost();
  for (let i = 1; i < 5; i++) markSaved(`doc:doc-000${i}`);
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

const stored = async (id: string) => (await api.getDocument(id)).blocks;
const hint = () => document.querySelector('.wl-doc__foreign')?.textContent ?? '';
/** Hält Speicherungen an, bis der Test sie freigibt. */
function hold() {
  const save = api.saveDocument;
  const waiting: (() => void)[] = [];
  api.saveDocument = async (id, blocks, base) => {
    await new Promise<void>((go) => waiting.push(go));
    return save(id, blocks, base);
  };
  return { waiting, release: () => act(async () => waiting.shift()!()), end: () => (api.saveDocument = save) };
}
let errors = (): string[] => [];
const open = async (blocks: BlockJson[]) => {
  const id = await note(api, blocks);
  saves = [];
  const view = await openNote(api, id);
  errors = () => view.errors;
  return { id, ...view, e: view.editor() };
};

/** Fremder Text zu `block` ist mit einer Speicherung gekommen und wartet auf die Tipp-Pause. */
async function waitingFor(id: string, e: ReturnType<Awaited<ReturnType<typeof openNote>>['editor']>, block: string) {
  e.cursor('c');
  e.type('1');
  await foreign(api, id, (bs) => setText(bs, block, 'dort'));
  await pass(10);
  e.type('2');
  await pass(500);
  expect(e.text(block)).toBe(block);
}

describe('Offene Notiz', () => {
  it('foreign text appears while the cursor stays', async () => {
    const { id, e } = await open([p('a', 'eins'), p('b', 'zwei'), p('c', 'drei')]);
    e.cursor('b', 1);
    e.type('X');
    await foreign(api, id, (bs) => {
      setText(bs, 'a', 'eins von dort');
      setText(bs, 'c', 'drei von dort');
      return [p('neu'), ...bs];
    });
    await pass(1100);
    expect(e.ids()).toEqual(['neu', 'a', 'b', 'c']);
    expect([e.text('a'), e.text('b'), e.text('c')]).toEqual(['eins von dort', 'zweXi', 'drei von dort']);
    expect(e.where()).toEqual({ id: 'b', offset: 4 });
    expect(hint()).toContain('Auf einem anderen Gerät geändert');
    await pass(6100);
    expect(hint()).toBe('');
    expect(await stored(id)).toEqual(e.blocks());
    expect(api.testing.conflicts).toEqual([]);
    expect(saveState()).toBe('saved');
  });

  it('im selben Block, ohne dass hier getippt wurde: Der Cursor bleibt an seiner Stelle', async () => {
    const { id, e } = await open([p('a', 'eins zwei'), p('b')]);
    e.cursor('a', 5);
    await foreign(api, id, (bs) => setText(bs, 'a', 'eins zwei drei'));
    await pass(50);
    expect(e.text('a')).toBe('eins zwei drei');
    expect(e.where()).toEqual({ id: 'a', offset: 4 });
    expect(saves).toHaveLength(0);
  });

  it('typing during a running save is kept', async () => {
    const { id, e } = await open([p('a'), p('b'), p('c')]);
    const h = hold();
    e.cursor('a');
    e.type(' hier');
    await pass(800);
    expect(h.waiting).toHaveLength(1);
    await foreign(api, id, (bs) => {
      setText(bs, 'b', 'dort');
      setText(bs, 'c', 'auch dort');
    });
    e.type(' weiter');
    e.cursor('b');
    e.type(' hier');
    h.end();
    await h.release();
    await pass(3000);
    expect([e.text('a'), e.text('b'), e.text('c')]).toEqual(['a hier weiter', 'b hier', 'auch dort']);
    expect(await stored(id)).toEqual(e.blocks());
    // Beide Texte zu b gibt es noch.
    expect(api.testing.conflicts.map((c) => [c.block, textOf({ content: c.value } as BlockJson)])).toContainEqual(['b', 'dort']);
  });

  it('nie zwei Speicherungen zugleich; die nächste kennt die Antwort der vorigen', async () => {
    const { id, e } = await open([p('a')]);
    const h = hold();
    e.cursor('a');
    e.type('1');
    await pass(800);
    e.type('2');
    await pass(2000);
    expect(h.waiting).toHaveLength(1);
    await h.release();
    await pass(0);
    expect(h.waiting).toHaveLength(1);
    await h.release();
    await pass(2000);
    expect(h.waiting).toHaveLength(0);
    expect(textOf((await stored(id))[0])).toBe('a12');
    expect(saves[1].base!.edited[0].before).toEqual(expect.objectContaining({ content: [{ type: 'text', text: 'a1', styles: {} }] }));
    expect(saveState()).toBe('saved');
  });

  it('undo does not remove foreign text', async () => {
    const { id, e } = await open([p('a', 'eins'), p('b', 'zwei'), p('c', 'drei')]);
    e.cursor('a');
    e.type(' hier');
    await pass(2000);
    await foreign(api, id, (bs) => {
      setText(bs, 'a', 'dort eins hier');
      setText(bs, 'b', 'dort');
      return [bs[0], p('neu'), bs[1]];
    });
    await pass(1100);
    expect(e.ids()).toEqual(['a', 'neu', 'b']);
    e.undo();
    expect([e.text('a'), e.text('neu'), e.text('b')]).toEqual(['dort eins', 'neu', 'dort']);
    e.undo();
    e.undo();
    expect(e.ids()).toEqual(['a', 'neu', 'b']);
    await pass(2000);
    expect(await stored(id)).toEqual(e.blocks());
    expect(api.testing.conflicts).toEqual([]);
  });

  it('Rückgängig lässt fremden Text mitten im hier Getippten stehen', async () => {
    const { id, e } = await open([p('a', ''), p('b')]);
    e.cursor('a');
    for (const c of 'eins zwei drei') e.type(c);
    await pass(2000);
    await foreign(api, id, (bs) => setText(bs, 'a', 'vorn eins dort zwei drei hinten'));
    await pass(1100);
    expect(e.text('a')).toBe('vorn eins dort zwei drei hinten');
    e.undo();
    expect(e.text('a')).toBe('vorn eins dort zwei drei hinten');
    // Danach Getipptes lässt sich wieder zurücknehmen.
    await pass(1000);
    e.cursor('a', 7);
    e.type('!');
    expect(e.text('a')).toBe('vorn eins dort zwei drei! hinten');
    e.undo();
    expect(e.text('a')).toBe('vorn eins dort zwei drei hinten');
  });

  it('Fremdes vorn und hinten im Block: Der Cursor in der Mitte bleibt, das eigene Tippen lässt sich zurücknehmen', async () => {
    const { id, e } = await open([p('a', 'eins zwei'), p('b')]);
    e.cursor('a', 5);
    e.type('hier');
    await pass(2000);
    expect(e.text('a')).toBe('einshier zwei');
    await foreign(api, id, (bs) => setText(bs, 'a', 'vorn einshier zwei hinten'));
    await pass(1100);
    expect(e.where()).toEqual({ id: 'a', offset: 13 });
    e.undo();
    expect(e.text('a')).toBe('vorn eins zwei hinten');
  });

  it('gelöscht, von dort zurückgekommen, Rückgängig: kein Block doppelt', async () => {
    const { id, e } = await open([p('a'), p('b'), p('x'), p('y'), p('c', 'c', p('k')), p('d')]);
    e.act((bn) => bn.removeBlocks(['b']));
    await pass(600); // ein eigener Schritt für „Rückgängig“
    e.act((bn) => bn.removeBlocks(['c']));
    await foreign(api, id, (bs) => {
      setText(bs, 'b', 'b von dort');
      setText(bs[4].children, 'k', 'k von dort');
    });
    await pass(3000);
    expect(e.ids().sort()).toEqual(['a', 'b', 'd', 'k', 'x', 'y']);
    e.undo(); // c und das eigene k
    e.undo(); // b steht schon da
    e.undo();
    await pass(3000);
    expect(errors()).toEqual([]);
    const all = (bs: BlockJson[]): BlockJson[] => bs.flatMap((x) => [x, ...all(x.children)]);
    expect(all(e.blocks()).map(textOf).sort()).toEqual(['a', 'b von dort', 'c', 'd', 'k', 'k von dort', 'x', 'y']);
    expect(new Set(all(e.blocks()).map((x) => x.id)).size).toBe(8);
    expect(await stored(id)).toEqual(e.blocks());
    expect(saveState()).toBe('saved');
  });

  it('Rückgängig nach einem Haken aus der Liste lässt fremden Text im selben Block stehen', async () => {
    const { id, e } = await open([task('a', 'Milch'), p('b')]);
    await act(async () => void (await api.setTaskDue(id, 'a', { at: 1_800_000_000_000, allDay: true, tz: 'Europe/Berlin' })));
    await pass(1100);
    await foreign(api, id, (bs) => {
      (bs[0].content as { text?: string }[])[0].text = 'Milch und Brot ';
    });
    await pass(1100);
    expect(e.text('a')).toBe('Milch und Brot ');
    e.undo();
    expect(e.text('a')).toContain('Milch und Brot');
  });

  it('applies only after the pause', async () => {
    const { id, e } = await open([p('a'), p('b')]);
    e.cursor('a');
    e.type('1');
    await foreign(api, id, (bs) => setText(bs, 'b', 'dort'));
    for (let i = 0; i < 6; i++) {
      await pass(900);
      expect(e.text('b')).toBe('b');
      e.type('x');
    }
    await pass(990);
    expect(e.text('b')).toBe('b');
    await pass(20);
    expect(e.text('b')).toBe('dort');
    expect(await stored(id)).toEqual(e.blocks());
  });

  it('waits for the end of an IME composition', async () => {
    const { id, e } = await open([p('a'), p('b')]);
    e.cursor('a');
    act(() => void fireEvent.compositionStart(e.dom));
    await foreign(api, id, (bs) => setText(bs, 'b', 'dort'));
    await pass(5000);
    expect(e.text('b')).toBe('b');
    act(() => void fireEvent.compositionEnd(e.dom));
    await pass(1100);
    expect(e.text('b')).toBe('dort');
  });

  it('loading alone sends no edits', async () => {
    // Ohne Vorgaben von BlockNote, wie von einem Agenten angelegt.
    const bare = (id: string): BlockJson => ({ id, type: 'paragraph', props: {}, content: [{ type: 'text', text: id, styles: {} }], children: [] });
    const { id, e } = await open([bare('a'), bare('b')]);
    await pass(2000);
    expect(saves).toHaveLength(0);
    e.cursor('a');
    e.type('1');
    await pass(3000);
    expect(saves).toHaveLength(1);
    expect(saves[0].base).toMatchObject({ edited: [{ id: 'a' }], removed: [], structure: null });
    expect((await stored(id))[1]).toEqual(bare('b'));
    expect(hint()).toBe('');
  });

  it('ohne Vorgaben gespeichert: Nur der bearbeitete Block wird geschrieben, und nichts kommt zurück', async () => {
    const bare = (id: string, type = 'paragraph', ...children: BlockJson[]): BlockJson => ({ id, type, props: {}, content: [{ type: 'text', text: id, styles: {} }], children });
    const doc = [bare('a'), bare('b', 'checkListItem', bare('kind')), { ...bare('c', 'heading'), props: { level: 2 } }, bare('d')];
    const { id, e } = await open(doc);
    const results: SaveResult[] = [];
    const save = api.saveDocument;
    api.saveDocument = async (...args) => (results.push(await save(...args)), results.at(-1)!);
    for (const text of ['1', '2']) {
      e.cursor('a');
      e.type(text);
      await pass(3000);
      expect(results.at(-1)).toMatchObject({ created: [], updated: ['a'], deleted: [], structureChanged: false });
      expect(results.at(-1)!.merged).toBeUndefined();
    }
    e.act((bn) => bn.updateBlock('b', { props: { checked: true } }));
    e.act((bn) => bn.moveBlocksUp('d'));
    await pass(3000);
    expect(results.at(-1)).toMatchObject({ created: [], updated: ['b'], deleted: [], structureChanged: true });
    expect(results.at(-1)!.merged).toBeUndefined();
    expect((await stored(id)).map((b) => [b.id, b.props])).toEqual([['a', {}], ['b', { checked: true }], ['d', {}], ['c', { level: 2 }]]);
    expect((await stored(id))[1].children).toEqual([bare('kind')]);
    // Von dort: Auch danach gilt die Form der Bibliothek.
    await foreign(api, id, (bs) => setText(bs, 'c', 'dort'));
    await pass(1100);
    e.cursor('c');
    e.type('!');
    await pass(3000);
    expect(results.at(-1)).toMatchObject({ updated: ['c'] });
    expect(results.at(-1)!.merged).toBeUndefined();
    expect((await stored(id))[3]).toMatchObject({ props: { level: 2 } });
    expect(textOf((await stored(id))[3])).toBe('dort!');
    // Drüben neu und auch ohne Vorgaben.
    await foreign(api, id, (bs) => [...bs, bare('neu')]);
    await pass(1100);
    e.type('?');
    await pass(3000);
    expect(results.at(-1)!.merged).toBeUndefined();
    expect((await stored(id))[4]).toEqual(bare('neu'));
    // Zurückgenommen, bevor gespeichert ist: nichts bearbeitet.
    e.cursor('a');
    e.type('x');
    e.undo();
    await pass(3000);
    expect(saves.at(-1)!.base).toMatchObject({ edited: [], removed: [], structure: null });
    expect(api.testing.conflicts).toEqual([]);
  });

  it('next save after a merge sends no foreign block as edited', async () => {
    const { id, e } = await open([p('a'), p('b'), p('c')]);
    await foreign(api, id, (bs) => {
      setText(bs, 'b', 'dort');
      return [bs[2], bs[0], p('neu', 'neu', p('kind')), bs[1]];
    });
    await pass(100);
    e.cursor('a');
    e.type('1');
    await pass(3000);
    expect(saves).toHaveLength(1);
    expect(saves[0].base).toMatchObject({ edited: [{ id: 'a' }], removed: [], structure: null });
    expect(await stored(id)).toEqual(e.blocks());
  });

  it('neue Notiz: Der erste Text ist eine Eingabe, eine leere Zeile davor bleibt', async () => {
    const { id, e } = await open([]);
    const [first] = e.ids();
    e.act((bn) => bn.insertBlocks([p('zwei', 'Text')], first, 'after'));
    await pass(3000);
    expect(e.ids()).toEqual([first, 'zwei']);
    expect(await stored(id)).toEqual(e.blocks());
    expect(saves).toHaveLength(1);
    expect(api.testing.conflicts).toEqual([]);
  });

  it('leere Notiz: Ein Ereignis ohne Änderung tut nichts, Text von dort ersetzt die leere Zeile', async () => {
    const { id, e } = await open([]);
    const before = e.ids();
    await act(async () => api.emit('documents-changed'));
    await pass(1100);
    expect(e.ids()).toEqual(before);
    expect(hint()).toBe('');
    await foreign(api, id, () => [p('dort')]);
    await pass(1100);
    expect(e.ids()).toEqual(['dort']);
    await foreign(api, id, () => []);
    await pass(1100);
    expect(e.blocks()).toHaveLength(1);
    expect(textOf(e.blocks()[0])).toBe('');
    expect(saves).toHaveLength(0);
  });

  it('hier seit dem Senden gelöscht: Fremder Text darin verschwindet nicht still', async () => {
    const { id, e } = await open([p('a'), p('b'), p('c')]);
    const h = hold();
    e.cursor('a');
    e.type('1');
    await pass(800);
    await foreign(api, id, (bs) => setText(bs, 'b', 'dort'));
    e.act((bn) => bn.removeBlocks(['b']));
    h.end();
    await h.release();
    await pass(4000);
    expect(e.text('b')).toBe('dort');
    expect(await stored(id)).toEqual(e.blocks());
  });

  it('hier gelöscht, während Fremdes dazu wartet, und übernommen, bevor das Löschen gespeichert ist: Es kommt zurück', async () => {
    const { id, e } = await open([task('a'), p('b'), p('c')]);
    await waitingFor(id, e, 'b');
    e.act((bn) => bn.removeBlocks(['b']));
    await act(async () => void (await api.setTaskChecked(id, 'a', true)));
    await pass(4000);
    expect(e.text('b')).toBe('dort');
    expect(await stored(id)).toEqual(e.blocks());
  });

  it('hier weitergetippt, wo Fremdes wartet, und übernommen, bevor es gespeichert ist: Der fremde Text bleibt wählbar', async () => {
    const { id, e } = await open([task('a'), p('b'), p('c')]);
    await waitingFor(id, e, 'b');
    e.cursor('b');
    e.type(' hier');
    await act(async () => void (await api.setTaskChecked(id, 'a', true)));
    await pass(4000);
    expect(e.text('b')).toBe('b hier');
    expect(api.testing.conflicts.map((c) => [c.block, textOf({ content: c.value } as BlockJson)])).toEqual([['b', 'dort']]);
    expect(await stored(id)).toEqual(e.blocks());
  });

  it('Laden dauert länger als die nächste Speicherung: Der alte Stand wird nicht mehr übernommen', async () => {
    const { id, e } = await open([p('a'), task('t')]);
    const get = api.getDocument;
    const loads: (() => void)[] = [];
    api.getDocument = async (...args) => {
      const doc = await get(...args);
      if (args[1]?.forEditor) await new Promise<void>((go) => loads.push(go));
      return doc;
    };
    await act(async () => api.emit('documents-changed'));
    await pass(10);
    expect(loads).toHaveLength(1);
    e.cursor('a');
    e.type('1');
    await pass(850);
    e.act(() => e.view.dispatch(e.view.state.tr.delete(e.view.state.selection.from - 1, e.view.state.selection.from)));
    api.getDocument = get;
    await act(async () => loads.shift()!());
    await act(async () => void (await api.setTaskChecked(id, 't', true)));
    await pass(4000);
    expect(e.text('a')).toBe('a');
    expect(await stored(id)).toEqual(e.blocks());
    expect(api.testing.conflicts).toEqual([]);
  });

  it('Wiederholen lässt fremden Text stehen', async () => {
    const { id, e } = await open([p('a', 'eins zwei drei'), p('b')]);
    e.cursor('a');
    e.act(() => e.view.dispatch(e.view.state.tr.delete(e.view.state.selection.from - 9, e.view.state.selection.from)));
    expect(e.text('a')).toBe('eins ');
    e.undo();
    await pass(2000);
    await foreign(api, id, (bs) => setText(bs, 'a', 'eins zwei dort drei'));
    await pass(1100);
    e.redo();
    expect(e.text('a')).toContain('dort');
  });

  it('nennt beim Speichern die Marke des Titels, die die Ansicht führt', async () => {
    const { id, e } = await open([p('a')]);
    fireEvent.change(document.querySelector('.wl-title')!, { target: { value: 'Neu' } });
    await pass(1000);
    e.cursor('a');
    e.type('1');
    await pass(1000);
    expect(saves.at(-1)!.base!.meta).toBe((await api.getDocument(id)).heads.meta);
  });

  it('die Tipp-Pause endet, auch wenn die Uhr zurückgestellt wird', async () => {
    const { id, e } = await open([p('a'), p('b')]);
    e.cursor('a');
    e.type('1');
    await foreign(api, id, (bs) => setText(bs, 'b', 'dort'));
    vi.setSystemTime(Date.now() - 3_600_000);
    await pass(3000);
    expect(e.text('b')).toBe('dort');
  });

  it('gescheitert, während Fremdes ankam: Inhalt und Ausgangsstand bleiben, der nächste Versuch bringt beides zusammen', async () => {
    const { id, e, errors } = await open([p('a'), p('b')]);
    e.cursor('a');
    e.type('1');
    api.testing.failNextSave();
    await foreign(api, id, (bs) => setText(bs, 'b', 'dort'));
    await pass(3000);
    expect(errors).toEqual([expect.stringContaining('Speichern fehlgeschlagen')]);
    expect(saveState()).toBe('failed');
    expect([e.text('a'), e.text('b')]).toEqual(['a1', 'b']);
    e.type('2');
    await pass(3000);
    expect([e.text('a'), e.text('b')]).toEqual(['a12', 'dort']);
    expect(await stored(id)).toEqual(e.blocks());
    expect(saveState()).toBe('saved');
    expect(api.testing.conflicts).toEqual([]);
  });

  it('geschlossen, während eine Übernahme wartet oder eine Speicherung läuft: alles gespeichert', async () => {
    const { id, e, unmount } = await open([p('a'), p('b')]);
    const h = hold();
    e.cursor('a');
    e.type('1');
    await pass(800);
    await foreign(api, id, (bs) => setText(bs, 'b', 'dort'));
    e.type('2');
    unmount();
    await h.release();
    await pass(0);
    expect(api.openDocuments.get(id)).toBe(1); // erst abgemeldet, wenn alles durch ist
    await h.release();
    await pass(100);
    expect((await stored(id)).map(textOf)).toEqual(['a12', 'dort']);
    expect(api.openDocuments.get(id)).toBeUndefined();
    expect(unsavedTexts()).toEqual([]);
  });

  it('beim Schließen gescheitert: Der Text wird aufgehoben', async () => {
    const { e, unmount } = await open([p('a')]);
    e.cursor('a');
    e.type(' wichtig');
    api.testing.failNextSave();
    unmount();
    await pass(100);
    expect(unsavedTexts()).toEqual([{ title: '', text: 'a wichtig' }]);
  });

  it('nichts zu schreiben: gilt nicht als offen und wird nicht von selbst wiederholt', async () => {
    const { id, e } = await open([p('a'), p('b')]);
    // Beide tippen dasselbe; hier ist die Fassung von dort noch nicht bekannt.
    e.cursor('a');
    e.type('1');
    await act(async () => {
      const { blocks } = await api.getDocument(id);
      setText(blocks, 'a', 'a1');
      api.testing.foreignEdit(id, blocks, 'Mac');
    });
    await pass(5000);
    const count = saves.length;
    expect(count).toBeLessThanOrEqual(2);
    expect(saveState()).toBe('saved');
    await pass(10_000);
    expect(saves).toHaveLength(count);
    e.type('2');
    await pass(3000);
    expect(textOf((await stored(id))[0])).toBe('a12');
    expect(api.testing.conflicts).toEqual([]);
  });
});

describe('Änderungen aus Liste und Board', () => {
  it('Haken: gleich gespeichert, danach steht nichts mehr aus; Zurücknehmen gilt', async () => {
    const { id, e } = await open([task('a'), p('b')]);
    await act(async () => void (await api.setTaskChecked(id, 'a', true)));
    await pass(50);
    expect(e.blocks()[0].props!.checked).toBe(true);
    expect(saves).toHaveLength(1);
    e.act((bn) => bn.updateBlock('a', { props: { checked: false } }));
    await pass(3000);
    expect((await stored(id))[0].props!.checked).toBe(false);
    expect(e.blocks()[0].props!.checked).toBe(false);
    expect(api.testing.conflicts).toEqual([]);
    expect(hint()).toBe('');
  });

  it('steht die Änderung schon da, wird trotzdem gespeichert', async () => {
    const { id, e } = await open([task('a'), p('b')]);
    e.act((bn) => bn.updateBlock('a', { props: { checked: true } }));
    await act(async () => void (await api.setTaskChecked(id, 'a', true)));
    await pass(3000);
    expect(saves.length).toBeGreaterThan(0);
    // Von dort zurückgenommen: Der alte Haken wird nicht noch einmal nachgetragen.
    await foreign(api, id, (bs) => void (bs[0].props!.checked = false));
    await pass(1100);
    e.cursor('b');
    e.type('1');
    await pass(3000);
    expect((await stored(id))[0].props!.checked).toBe(false);
    expect(await stored(id)).toEqual(e.blocks());
  });

  it('wartender fremder Text kommt vor der Fälligkeit', async () => {
    const { id, e } = await open([task('a', 'Milch'), p('b')]);
    e.cursor('b');
    e.type('1');
    await foreign(api, id, (bs) => setText(bs, 'a', 'Milch und Brot'));
    await pass(10);
    e.type('2');
    expect(e.text('a')).toBe('Milch');
    await act(async () => void (await api.setTaskDue(id, 'a', { at: 1_800_000_000_000, allDay: true, tz: 'Europe/Berlin' })));
    await pass(3000);
    expect(e.text('a')).toContain('Milch und Brot');
    expect(JSON.stringify(e.blocks()[0])).toContain('1800000000000');
    expect(await stored(id)).toEqual(e.blocks());
    expect(api.testing.conflicts).toEqual([]);
  });

  it('während einer Speicherung: erst das Fremde aus ihrer Antwort, dann die Fälligkeit', async () => {
    const { id, e } = await open([task('a', 'Milch'), p('b')]);
    const h = hold();
    e.cursor('b');
    e.type('1');
    await pass(800);
    await foreign(api, id, (bs) => setText(bs, 'a', 'Milch und Brot'));
    await act(async () => void (await api.setTaskDue(id, 'a', { at: 1_800_000_000_000, allDay: true, tz: 'Europe/Berlin' })));
    expect(JSON.stringify(e.blocks())).not.toContain('1800000000000');
    h.end();
    await h.release();
    await pass(3000);
    expect(e.text('a')).toContain('Milch und Brot');
    expect(JSON.stringify(e.blocks()[0])).toContain('1800000000000');
    expect((await stored(id)).map(textOf)).toEqual(e.blocks().map(textOf)); // die Bibliothek teilt den Text anders auf
    expect(api.testing.conflicts).toEqual([]);
  });

  it('während einer Komposition: Haken und Fremdes warten zusammen, das Fremde zuerst', async () => {
    const { id, e } = await open([task('a', 'Milch'), p('b')]);
    e.cursor('b');
    act(() => void fireEvent.compositionStart(e.dom));
    await foreign(api, id, (bs) => setText(bs, 'a', 'Milch und Brot'));
    await act(async () => void (await api.setTaskDue(id, 'a', { at: 1_800_000_000_000, allDay: true, tz: 'Europe/Berlin' })));
    await pass(3000);
    expect([e.text('a'), saves.length]).toEqual(['Milch', 0]);
    act(() => void fireEvent.compositionEnd(e.dom));
    await pass(3000);
    expect(e.text('a')).toContain('Milch und Brot');
    expect(JSON.stringify(e.blocks()[0])).toContain('1800000000000');
    expect((await stored(id)).map(textOf)).toEqual(e.blocks().map(textOf)); // die Bibliothek teilt den Text anders auf
    expect(api.testing.conflicts).toEqual([]);
  });

  /** Geladen wird, während die Speicherung nach einer Änderung in der Liste läuft; sie scheitert danach. */
  async function failsAfterList(blocks: BlockJson[], edit: (e: Awaited<ReturnType<typeof open>>['e']) => void) {
    const { id, e, errors } = await open([task('t'), ...blocks]);
    const h = hold();
    e.cursor('t');
    e.type(' EINS');
    await act(async () => api.emit('documents-changed')); // startet die erste Speicherung
    await pass(10);
    edit(e);
    await act(async () => void (await api.setTaskChecked(id, 't', true)));
    await h.release();
    await pass(10);
    expect(h.waiting).toHaveLength(1);
    api.testing.failNextSave();
    h.end();
    return { id, e, errors, h };
  }

  it('die Speicherung nach einem Haken in der Liste scheitert: Getipptes, Eingefügtes, Gelöschtes und Verschobenes bleibt', async () => {
    const { id, e, errors, h } = await failsAfterList([p('b'), p('weg'), p('d'), p('c')], (e) => {
      e.cursor('b');
      e.type(' ZWEI');
      e.act((bn) => bn.insertBlocks([p('neu')], 'b', 'after'));
      e.act((bn) => bn.removeBlocks(['weg']));
      e.act((bn) => bn.moveBlocksUp('c'));
    });
    await h.release();
    await pass(3000);
    expect(errors).toHaveLength(1);
    expect(e.blocks().map(textOf)).toEqual(['t EINS', 'b ZWEI', 'neu', 'c', 'd']);
    e.cursor('d');
    e.type('!');
    await pass(3000);
    expect(e.blocks().map(textOf)).toEqual(['t EINS', 'b ZWEI', 'neu', 'c', 'd!']);
    expect(await stored(id)).toEqual(e.blocks());
    expect(api.testing.conflicts).toEqual([]);
    expect(saveState()).toBe('saved');
  });

  it('dasselbe, und drüben liegt sie im Papierkorb: Die Notiz bleibt bearbeitbar', async () => {
    const { id, e, h } = await failsAfterList([p('b')], (e) => {
      e.cursor('b');
      e.type(' ZWEI');
    });
    await api.trash(id);
    await h.release();
    await pass(3000);
    expect(document.body.textContent).not.toContain('liegt im Papierkorb');
    expect(e.text('b')).toBe('b ZWEI');
    e.type('!');
    await pass(3000);
    const now = await api.getDocument(id);
    expect([now.deletedAt, textOf(now.blocks[1])]).toEqual([null, 'b ZWEI!']);
  });

  it('dort dasselbe getippt und dazu abgehakt: Der Haken erscheint', async () => {
    const { id, e } = await open([task('a', 'Milch'), p('b')]);
    e.cursor('a');
    e.type('!');
    await foreign(api, id, (bs) => {
      setText(bs, 'a', 'Milch!');
      bs[0].props!.checked = true;
    });
    await pass(4000);
    expect(e.blocks()[0]).toMatchObject({ props: { checked: true }, content: [{ text: 'Milch!' }] });
    expect(await stored(id)).toEqual(e.blocks());
    expect(api.testing.conflicts).toEqual([]);
  });

  it('in der Liste abgehakt, drüben gelöscht: Der Block verschwindet auch hier', async () => {
    const { id, e } = await open([task('a'), p('b')]);
    const h = hold();
    await act(async () => void (await api.setTaskChecked(id, 'a', true)));
    await foreign(api, id, (bs) => bs.slice(1));
    h.end();
    await h.release();
    await pass(4000);
    e.cursor('b');
    e.type('1');
    await pass(4000);
    expect(e.ids()).toEqual(['b']);
    expect(await stored(id)).toEqual(e.blocks());
  });

  it('leere Notiz, drüben beschrieben: Der leere Absatz des Editors verschwindet', async () => {
    const { id, e } = await open([]);
    await foreign(api, id, () => [p('neu')]);
    await pass(3000);
    expect(e.ids()).toEqual(['neu']);
  });

  it('Ziehen ohne `dragend`: Die nächste Zeigerbewegung ohne Taste gibt die Übernahme frei', async () => {
    const { id, e } = await open([p('a'), p('b')]);
    act(() => void document.body.dispatchEvent(new Event('dragstart', { bubbles: true })));
    await foreign(api, id, (bs) => setText(bs, 'a', 'dort'));
    await pass(3000);
    expect(e.text('a')).toBe('a');
    act(() => void document.body.dispatchEvent(new MouseEvent('pointermove', { buttons: 0, bubbles: true })));
    await pass(1100);
    expect(e.text('a')).toBe('dort');
  });

  it('angehängter Block: einmal, auch wenn er schon übernommen ist', async () => {
    const { id, e } = await open([p('a')]);
    const h = hold();
    e.cursor('a');
    e.type('1');
    await pass(800);
    await act(async () => void (await api.appendBlocks(id, [task('neu')])));
    h.end();
    await h.release();
    await pass(3000);
    expect(e.ids()).toEqual(['a', 'neu']);
    expect(await stored(id)).toEqual(e.blocks());
    expect(hint()).toBe('');
    // Löschen gilt: Es steht nichts mehr aus.
    e.act((bn) => bn.removeBlocks(['neu']));
    await pass(3000);
    expect(await stored(id)).toEqual([expect.objectContaining({ id: 'a' })]);
  });
});
