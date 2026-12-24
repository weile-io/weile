// Dieselbe Notiz in zwei Fenstern der App, beide mit dem echten Editor.
import { act, cleanup, fireEvent } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createMemoryApi } from '../api/memory';
import type { WeileApi } from '../api/types';
import { docLinkStore, personStore, watchLabels } from '../editor/docLinkStore';
import { clearLost } from '../lib/pendingSaves';
import { completePerson } from '../lib/people';
import { note, openNote, p, pass, stubLayout, textOf, type MemoryApi } from '../test/editor';
import { syncStatus } from '../test/sync';

let api: MemoryApi;
beforeEach(() => {
  vi.useFakeTimers();
  stubLayout();
  api = createMemoryApi();
});
afterEach(async () => {
  cleanup();
  await pass(5000);
  clearLost();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

/** Wie `tell_others` in der App: Was ein Fenster speichert, erfahren die anderen und nicht es selbst. */
function windows(n: number): WeileApi[] {
  const heard = Array.from({ length: n }, () => new Set<(id: string) => void>());
  return heard.map((own) => {
    const tell = (id: string) => heard.filter((h) => h !== own).forEach((h) => h.forEach((f) => f(id)));
    const mine: Partial<WeileApi> = {
      saveDocument: async (id, ...rest) => {
        const r = await api.saveDocument(id, ...rest);
        if (r.structureChanged || r.created.length || r.updated.length || r.deleted.length) tell(id);
        return r;
      },
      setTitle: async (id, ...rest) => {
        const r = await api.setTitle(id, ...rest);
        tell(id);
        return r;
      },
      updatePerson: async (id, ...rest) => {
        const r = await api.updatePerson(id, ...rest);
        tell(id);
        return r;
      },
      onDocumentsChanged: (h) => {
        own.add(h);
        return () => void own.delete(h);
      },
    };
    return Object.assign(Object.create(api) as WeileApi, mine);
  });
}
const stored = async (id: string, block: string) => textOf((await api.getDocument(id)).blocks.find((b) => b.id === block));
const hint = (root: HTMLElement) => root.querySelector('.wl-doc__foreign')?.textContent ?? '';
const notice = () => [...document.querySelectorAll('.wl-notice--float')].map((n) => n.querySelector('span')!.textContent);

async function both(texts: string[] = ['Einkauf: ', 'weiter']) {
  const id = await note(api, texts.map((text, i) => p('ab'[i], text)), 'Liste');
  const [a, b] = windows(2);
  const [main, other] = [await openNote(a, id), await openNote(b, id)];
  return { id, main, other };
}

describe('eine Notiz in zwei Fenstern', () => {
  it('was eines speichert, steht im anderen, ohne dass der Cursor springt oder etwas zurückkommt', async () => {
    const { id, main, other } = await both();
    const save = vi.spyOn(api, 'saveDocument');
    other.editor().cursor('b', 2);
    const at = other.editor().where();
    main.editor().cursor('a');
    main.editor().type('Milch und Brot');
    await pass(12_000);
    expect(other.editor().text('a')).toBe('Einkauf: Milch und Brot');
    expect(other.editor().where()).toEqual(at);
    expect(save).toHaveBeenCalledTimes(1);
    expect([hint(main.container), notice()]).toEqual(['', []]);
    other.editor().cursor('a');
    other.editor().type(' Eier');
    await pass(3000);
    expect(hint(main.container)).toBe('In einem anderen Fenster geändert');
    expect(await stored(id, 'a')).toBe('Einkauf: Milch und Brot Eier');
    expect(main.editor().text('a')).toBe('Einkauf: Milch und Brot Eier');
    await pass(20_000);
    expect([save.mock.calls.length, api.testing.conflicts, notice()]).toEqual([2, [], []]);
  });

  it('beide tippen zugleich in verschiedenen Zeilen: Beides bleibt, und beide zeigen dasselbe', async () => {
    const { id, main, other } = await both();
    main.editor().cursor('a');
    other.editor().cursor('b');
    for (const c of 'Milch und Brot') {
      main.editor().type(c);
      await pass(120);
      other.editor().type(c);
      await pass(130);
    }
    await pass(5000);
    const want = ['Einkauf: Milch und Brot', 'weiterMilch und Brot'];
    for (const w of [main, other]) expect(['a', 'b'].map((x) => w.editor().text(x))).toEqual(want);
    expect(await Promise.all(['a', 'b'].map((x) => stored(id, x)))).toEqual(want);
    expect(notice()).toEqual([]);
  });

  it('beide zugleich in derselben Zeile, ohne Wahl zwischen Fassungen: Beide sagen, wo der ersetzte Text steht', async () => {
    api.putSync(syncStatus({ available: false }));
    const { id, main, other } = await both();
    main.editor().cursor('a');
    other.editor().cursor('a');
    main.editor().type('Milch');
    other.editor().type('Eier');
    await pass(6000);
    const kept = await stored(id, 'a');
    expect(['Einkauf: Milch', 'Einkauf: Eier']).toContain(kept);
    for (const w of [main, other]) expect(w.editor().text('a')).toBe(kept);
    const said = 'Hier wurde in zwei Fenstern zugleich geschrieben, und ein Text hat den anderen ersetzt. Der ersetzte steht im Verlauf des Blocks.';
    expect(notice()).toEqual([said, said]);
    fireEvent.click([...document.querySelectorAll('button')].find((b) => b.textContent === 'Verlauf ansehen')!);
    await pass(100);
    const history = document.querySelector('[role="dialog"]')!.textContent;
    expect([history!.includes('Milch'), history!.includes('Eier')]).toEqual([true, true]);
    expect(notice()).toHaveLength(1);
  });

  it('in mehreren Zeilen zugleich: Die Meldung sagt es, und jeder Verlauf ist von dort zu erreichen', async () => {
    api.putSync(syncStatus({ available: false }));
    const { main, other } = await both();
    for (const [w, text] of [[main, 'Milch'], [other, 'Eier']] as const) {
      for (const line of ['a', 'b']) {
        w.editor().cursor(line);
        w.editor().type(text);
      }
    }
    await pass(6000);
    const said = 'Hier wurde in zwei Fenstern zugleich geschrieben, und an 2 Stellen hat ein Text den anderen ersetzt. Die ersetzten stehen im Verlauf der Blöcke.';
    expect(notice()).toEqual([said, said]);
    const seen: string[] = [];
    for (const left of ['Hier wurde in zwei Fenstern zugleich geschrieben, und ein Text hat', undefined]) {
      fireEvent.click([...main.container.querySelectorAll('button')].find((b) => b.textContent === 'Verlauf ansehen')!);
      await pass(100);
      const dialog = document.querySelector('[role="dialog"]')!;
      seen.push(dialog.textContent!.includes('weiter') ? 'b' : 'a');
      expect(notice().filter((x) => x !== said)).toEqual(left ? [expect.stringContaining(left)] : []);
      fireEvent.keyDown(dialog, { key: 'Escape' });
      await pass(100);
    }
    expect(seen.sort()).toEqual(['a', 'b']);
  });

  it('eine zweite Meldung verdrängt die erste nicht', async () => {
    api.putSync(syncStatus({ available: false }));
    const { main, other } = await both();
    for (const line of ['a', 'b']) {
      main.editor().cursor(line);
      other.editor().cursor(line);
      main.editor().type('Milch');
      other.editor().type('Eier');
      await pass(6000);
    }
    const said = expect.stringContaining('an 2 Stellen');
    expect(notice()).toEqual([said, said]);
  });

  it('eine Zeile, die ein Fenster löscht und das andere ändert, bleibt: Ersetzt wurde nichts', async () => {
    api.putSync(syncStatus({ available: false }));
    const { id, main, other } = await both();
    const loaded = await api.getDocument(id);
    main.editor().cursor('b');
    main.editor().type(' geht es');
    const b = loaded.blocks.find((x) => x.id === 'b')!;
    const gone = [{ id: 'b', heads: loaded.heads.blocks.b, before: b }];
    await act(async () => {
      await api.saveDocument(id, loaded.blocks.filter((x) => x !== b), { meta: loaded.heads.meta, edited: [], removed: gone, structure: loaded.heads.structure });
      api.emit('documents-changed', id);
    });
    await pass(6000);
    for (const w of [main, other]) expect(w.editor().text('b')).toBe('weiter geht es');
    expect(api.testing.conflicts).toHaveLength(1);
    expect(notice()).toEqual([]);
  });

  it('was beim Öffnen schon ersetzt war, meldet niemand; mit einer Wahl gibt es die Meldung nicht', async () => {
    const { id, main, other } = await both();
    main.editor().cursor('a');
    other.editor().cursor('a');
    main.editor().type('Milch');
    other.editor().type('Eier');
    await pass(6000);
    expect(api.testing.conflicts).toHaveLength(1);
    expect(notice()).toEqual([]);
    main.unmount();
    other.unmount();
    api.putSync(syncStatus({ available: false }));
    const again = await openNote(windows(1)[0], id);
    again.editor().cursor('b');
    again.editor().type('!');
    await act(async () => api.emit('documents-changed'));
    await pass(6000);
    expect(notice()).toEqual([]);
  });

  it('beide ändern den Titel: Der ersetzte steht in der Meldung', async () => {
    api.putSync(syncStatus({ available: false }));
    const { id, main, other } = await both();
    const field = (w: typeof main) => w.container.querySelector<HTMLInputElement>('.wl-title')!;
    fireEvent.change(field(main), { target: { value: 'Einkauf' } });
    fireEvent.change(field(other), { target: { value: 'Besorgen' } });
    await pass(6000);
    const { title } = await api.getDocument(id);
    const lost = title === 'Einkauf' ? 'Besorgen' : 'Einkauf';
    const said = `Der Titel wurde in zwei Fenstern zugleich geändert. Ersetzt wurde „${lost}“.`;
    expect(notice()).toEqual([said, said]);
  });
});

it('ein Name, der in einem Fenster geändert wird, erscheint im anderen, ohne dass es nach vorn kommt', async () => {
  const linked = await note(api, [p('x')], 'Angebot');
  const person = await api.createPerson(completePerson({ firstName: 'Anna', lastName: 'Berger' }));
  const content = [{ type: 'docLink', props: { documentId: linked } }, { type: 'personMention', props: { personId: person.id } }];
  const id = await note(api, [{ ...p('a'), content }, p('b')]);
  const [main, other] = windows(2);
  docLinkStore.setLoader((doc) => api.documentMeta(doc));
  personStore.setLoader((x) => api.getPerson(x));
  const off = watchLabels(other);
  docLinkStore.outdate(); // Kennungen wiederholen sich von Test zu Test
  personStore.outdate();
  const { container } = await openNote(other, id);
  await pass(50);
  const line = () => container.querySelector('.bn-block[data-id="a"]')!.textContent;
  expect(line()).toMatch(/Angebot.*Anna Berger/);
  await act(async () => void (await main.setTitle(linked, 'Vertrag')));
  await act(async () => void (await main.updatePerson(person.id, completePerson({ firstName: 'Anna', lastName: 'Meier' }))));
  await pass(100);
  expect(line()).toMatch(/Vertrag.*Anna Meier/);
  off();
});
