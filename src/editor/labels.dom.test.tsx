// Der echte Editor: Namen in Links und Erwähnungen folgen, wenn woanders umbenannt, gelöscht oder zurückgeholt wird.
import { act, cleanup } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createMemoryApi } from '../api/memory';
import { clearLost } from '../lib/pendingSaves';
import { completePerson } from '../lib/people';
import { note, openNote, p, pass, stubLayout, type MemoryApi } from '../test/editor';
import { docLinkStore, personStore, watchLabels } from './docLinkStore';

let api: MemoryApi;
let off = () => {};
beforeEach(() => {
  vi.useFakeTimers();
  stubLayout();
  api = createMemoryApi();
  docLinkStore.setLoader((id) => api.getDocument(id));
  personStore.setLoader((id) => api.getPerson(id));
  off = watchLabels(api);
});
afterEach(async () => {
  cleanup();
  off();
  await pass(100);
  clearLost();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

/** Eine offene Notiz mit einem Link und einer Erwähnung; `seen` sammelt alles, was dort je stand. */
async function world() {
  const linked = await note(api, [p('x')], 'Angebot');
  const person = await api.createPerson(completePerson({ firstName: 'Anna', lastName: 'Berger' }));
  const id = await note(api, [
    { ...p('a'), content: [{ type: 'docLink', props: { documentId: linked } }, { type: 'text', text: ' ', styles: {} }, { type: 'personMention', props: { personId: person.id } }] },
    p('b', 'weiter'),
  ]);
  const view = await openNote(api, id);
  await pass(50);
  const line = () => view.container.querySelector('.bn-block[data-id="a"]')?.textContent?.trim() ?? '';
  const seen: string[] = [line()];
  const observer = new MutationObserver(() => line() && line() !== seen[seen.length - 1] && seen.push(line()));
  observer.observe(view.container, { subtree: true, childList: true, characterData: true });
  const save = vi.spyOn(api, 'saveDocument');
  return { ...view, id, linked, person, line, seen, save };
}

describe('Namen in Links und Erwähnungen', () => {
  it('umbenannt: erscheint ohne Umweg, ohne Speichern, und der Cursor bleibt', async () => {
    const { linked, person, seen, editor, save } = await world();
    const e = editor();
    e.cursor('b', 3);
    const before = [e.where(), e.view.state.doc.toJSON()];
    expect(seen).toEqual([expect.stringMatching(/Angebot.*Anna Berger/)]);
    await act(async () => api.testing.foreignTitle(linked, 'Vertrag'));
    await pass(100);
    await act(async () => api.testing.foreignPerson(person.id, completePerson({ firstName: 'Anna', lastName: 'Meier' })));
    await pass(3000);
    expect(seen).toEqual([expect.stringMatching(/Angebot.*Berger/), expect.stringMatching(/Vertrag.*Berger/), expect.stringMatching(/Vertrag.*Meier/)]);
    expect([e.where(), e.view.state.doc.toJSON()]).toEqual(before);
    expect(save).not.toHaveBeenCalled();
  });

  it('in den Papierkorb und zurück', async () => {
    const { linked, line } = await world();
    await api.trash(linked);
    await act(async () => api.emit('documents-changed', linked));
    await pass(100);
    expect(line()).not.toContain('Angebot');
    await api.restore(linked);
    await act(async () => api.emit('documents-changed', linked));
    await pass(100);
    expect(line()).toContain('Angebot');
  });

  it('im anderen Fenster geändert: spätestens, wenn dieses wieder nach vorn kommt', async () => {
    const { linked, line } = await world();
    await api.setTitle(linked, 'Vertrag');
    await act(async () => void window.dispatchEvent(new Event('focus')));
    await pass(100);
    expect(line()).toContain('Vertrag');
  });

  it('scheitert das Nachladen, bleibt der Name stehen; eine überholte Antwort zählt nicht', async () => {
    const { linked, seen, line } = await world();
    const get = api.getDocument;
    api.getDocument = () => Promise.reject(new Error('Datenbank gesperrt'));
    await act(async () => api.emit('documents-changed', linked));
    await pass(100);
    expect(seen).toHaveLength(1);
    const answers: (() => void)[] = [];
    api.getDocument = async (id) => {
      const d = await get(id);
      await new Promise<void>((go) => answers.push(go));
      return d;
    };
    await act(async () => api.testing.foreignTitle(linked, 'eins'));
    await pass(10);
    await act(async () => api.testing.foreignTitle(linked, 'zwei'));
    await pass(10);
    // Je Name läuft ein Laden: Das zweite beginnt, wenn das erste geantwortet hat.
    expect(answers).toHaveLength(1);
    for (let i = 0; i < 2; i++) {
      await act(async () => answers.splice(0).forEach((go) => go()));
      await pass(10);
      expect(line()).not.toContain('eins');
    }
    expect(line()).toContain('zwei');
  });
});
