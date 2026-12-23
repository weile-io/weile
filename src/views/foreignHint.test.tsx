// Der Hinweis über einer offenen Notiz oder Person sagt, woher das Übernommene kam.
import { act, cleanup, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createMemoryApi } from '../api/memory';
import type { BlockJson } from '../api/types';
import { setLang } from '../i18n';
import { clearLost } from '../lib/pendingSaves';
import { completePerson, personData } from '../lib/people';
import { foreign, note, openNote, p, pass, setText, stubLayout, type MemoryApi } from '../test/editor';
import { DocumentView } from './DocumentView';
import { openPerson, type } from '../test/person';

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
  setLang('de');
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

const hint = () => document.querySelector('.wl-doc__foreign')?.textContent ?? '';
/** Wie ein zweites Fenster dieses Geräts. */
const window2 = (id: string, change: (blocks: BlockJson[]) => void) =>
  act(async () => {
    const { blocks } = await api.getDocument(id);
    change(blocks);
    await api.saveDocument(id, blocks);
    api.emit('documents-changed');
  });

describe('Notiz', () => {
  it('nennt das andere Gerät', async () => {
    const id = await note(api, [p('a'), p('b')]);
    await openNote(api, id);
    await foreign(api, id, (bs) => setText(bs, 'a', 'dort'), 'Laptop');
    await pass(100);
    expect(hint()).toBe('Auf Laptop geändert');
  });

  it('ein Gerät ohne Namen; auch auf Englisch', async () => {
    const id = await note(api, [p('a')]);
    await openNote(api, id);
    await foreign(api, id, (bs) => setText(bs, 'a', 'dort'));
    await pass(100);
    expect(hint()).toBe('Auf einem anderen Gerät geändert');
    setLang('en');
    await window2(id, (bs) => setText(bs, 'a', 'da'));
    await pass(100);
    expect(hint()).toBe('Changed in another window');
  });

  it('ein anderes Fenster dieses Geräts, auch nach einer Änderung von dort', async () => {
    const id = await note(api, [p('a'), p('b')]);
    await openNote(api, id);
    await foreign(api, id, (bs) => setText(bs, 'a', 'dort'), 'Laptop');
    await pass(100);
    await window2(id, (bs) => setText(bs, 'b', 'da'));
    await pass(100);
    expect(hint()).toBe('In einem anderen Fenster geändert');
  });

  it('neuer, gelöschter und verschobener Block', async () => {
    const id = await note(api, [p('a'), p('b')]);
    await openNote(api, id);
    for (const change of [(bs: BlockJson[]) => [...bs, p('neu')], (bs: BlockJson[]) => bs.slice(1), (bs: BlockJson[]) => [...bs].reverse()]) {
      await foreign(api, id, change, 'Laptop');
      await pass(100);
      expect(hint()).toBe('Auf Laptop geändert');
      await pass(7000);
      expect(hint()).toBe('');
    }
  });

  it('kommt es mit der eigenen Speicherung, zählt nicht diese', async () => {
    const id = await note(api, [p('a'), p('b')]);
    const e = (await openNote(api, id)).editor();
    e.cursor('b');
    e.type('1');
    await foreign(api, id, (bs) => setText(bs, 'a', 'dort'), 'Laptop');
    await pass(3000);
    expect((await api.getDocument(id)).blocks.map((b) => b.id)).toEqual(['a', 'b']);
    expect([e.text('a'), e.text('b')]).toEqual(['dort', 'b1']);
    expect(hint()).toBe('Auf Laptop geändert');
  });

  it('vorher hier gespeichert: Das eigene Speichern ist kein anderes Fenster, und das fremde Gerät bleibt benannt', async () => {
    const id = await note(api, [p('a'), p('b')]);
    const e = (await openNote(api, id)).editor();
    e.cursor('a');
    e.type('1');
    await pass(3000);
    expect(hint()).toBe('');
    await foreign(api, id, (bs) => setText(bs, 'a', 'dort'), 'Laptop');
    await pass(100);
    expect(hint()).toBe('Auf Laptop geändert');
  });

  it('Titel', async () => {
    const id = await note(api, [p('a')], 'Alt');
    await openNote(api, id);
    await act(async () => api.testing.foreignTitle(id, 'Dort', 'Laptop'));
    await pass(100);
    expect(screen.getByLabelText('Titel')).toHaveValue('Dort');
    expect(hint()).toBe('Auf Laptop geändert');
    await pass(7000);
    await act(async () => {
      await api.setTitle(id, 'Da');
      api.emit('documents-changed');
    });
    await pass(100);
    expect(hint()).toBe('In einem anderen Fenster geändert');
  });

  it('Titel und Text zusammen: Beides kam von dort', async () => {
    const id = await note(api, [p('a')], 'Alt');
    await openNote(api, id);
    await act(async () => {
      api.testing.foreignTitle(id, 'Dort', 'Laptop');
      api.testing.foreignEdit(id, [p('a', 'dort')], 'Laptop');
    });
    await pass(1500);
    expect(hint()).toBe('Auf Laptop geändert');
  });

  it('lässt sich nicht sagen, woher: ohne Namen, und nichts scheitert', async () => {
    const id = await note(api, [p('a')]);
    const { errors } = await openNote(api, id);
    api.syncAdoptedFrom = () => Promise.reject(new Error('gesperrt'));
    await foreign(api, id, (bs) => setText(bs, 'a', 'dort'), 'Laptop');
    await pass(100);
    expect(hint()).toBe('Auf einem anderen Gerät geändert');
    expect(errors).toEqual([]);
  });

  it('eine späte Antwort überholt keine neuere und gehört nicht zur nächsten Notiz', async () => {
    const [id, other] = [await note(api, [p('a')]), await note(api, [p('x')])];
    const view = await openNote(api, id);
    const answers: ((device: string) => void)[] = [];
    api.syncAdoptedFrom = () => new Promise((ok) => answers.push(ok));
    for (const text of ['dort', 'da', 'danach']) {
      await foreign(api, id, (bs) => setText(bs, 'a', text));
      await pass(100);
    }
    await act(async () => answers[1]('Mac'));
    expect(hint()).toBe('');
    await act(async () => answers[2]('Laptop'));
    await act(async () => answers[0]('Mac'));
    expect(hint()).toBe('Auf Laptop geändert');
    await foreign(api, id, (bs) => setText(bs, 'a', 'zuletzt'));
    await pass(100);
    view.rerender(<DocumentView {...view.props} id={other} />);
    await pass(100);
    await act(async () => answers[3]('Mac'));
    expect(hint()).toBe('');
  });

  it('gefragt wird nur, wenn es etwas zu zeigen gibt', async () => {
    const id = await note(api, [p('a'), p('b')]);
    const ask = vi.spyOn(api, 'syncAdoptedFrom');
    const e = (await openNote(api, id)).editor();
    e.cursor('a');
    e.type('1');
    await act(async () => api.emit('documents-changed'));
    await pass(3000);
    expect(ask).not.toHaveBeenCalled();
    await foreign(api, id, (bs) => setText(bs, 'b', 'dort'));
    await pass(100);
    expect(ask).toHaveBeenCalledTimes(1);
  });
});

describe('Person', () => {
  const window2 = (id: string, company: string) =>
    act(async () => {
      await api.updatePerson(id, { ...personData(await api.getPerson(id)), company });
      api.emit('documents-changed');
    });

  it('nennt das andere Gerät bzw. das andere Fenster', async () => {
    const { id } = await api.createPerson(completePerson({ firstName: 'Anna' }));
    await openPerson(api, id);
    await act(async () => api.testing.foreignPerson(id, { company: 'Dort' }, 'Laptop'));
    await pass(100);
    expect(hint()).toBe('Auf Laptop geändert');
    await window2(id, 'Da');
    await pass(100);
    expect(hint()).toBe('In einem anderen Fenster geändert');
  });

  it('nach eigenem Speichern', async () => {
    const { id } = await api.createPerson(completePerson({ firstName: 'Anna' }));
    await openPerson(api, id);
    type('Vorname', 'Anne');
    await pass(2000);
    expect(hint()).toBe('');
    await act(async () => api.testing.foreignPerson(id, { company: 'Dort' }, 'Laptop'));
    await pass(100);
    expect(hint()).toBe('Auf Laptop geändert');
  });

  it('kommt es mit der eigenen Speicherung', async () => {
    const { id } = await api.createPerson(completePerson({ firstName: 'Anna' }));
    await openPerson(api, id);
    type('Vorname', 'Anne');
    await act(async () => {
      const emit = api.emit;
      api.testing.foreignPerson(id, { company: 'Dort' }, 'Laptop');
      emit('documents-changed');
    });
    await pass(2000);
    expect(hint()).toBe('Auf Laptop geändert');
  });
});
