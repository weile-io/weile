// „Auf zwei Geräten geändert“: ansehen und entscheiden, mit dem echten Editor.
import { act, cleanup, fireEvent, screen, within } from '@testing-library/react';
import { render } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { App } from '../App';
import { DocWindow } from '../DocWindow';
import { createMemoryApi } from '../api/memory';
import type { BlockJson } from '../api/types';
import { setLang } from '../i18n';
import { afterwards, sideViews } from '../lib/conflicts';
import { clearLost } from '../lib/pendingSaves';
import { clash, personClash, titleClash } from '../test/conflicts';
import { editorIn, foreign, note, openNote, p, pass, setText, stubLayout, task, type MemoryApi } from '../test/editor';
import { field, openPerson, type } from '../test/person';
import { noteWindowApi, syncStatus } from '../test/sync';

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

const dialog = () => screen.queryByRole('dialog', { name: 'Auf zwei Geräten geändert' });
const sides = () => within(within(dialog()!).getAllByRole('list')[0]).getAllByRole('listitem').filter((li) => li.classList.contains('wl-conflict__side'));
const hint = () => document.querySelector('.wl-doc__foreign')?.textContent ?? '';
const line = () => [...document.querySelectorAll('.wl-conflicts__long')].map((x) => x.textContent).join('');
/** Klick, und warten, bis alles nachgeführt ist. */
const click = async (name: string | RegExp, root: HTMLElement = document.body) => {
  const button = within(root).getByRole('button', { name });
  act(() => button.focus());
  fireEvent.click(button);
  await pass(200);
};
const take = (n: number, name: string | RegExp = 'Diese Fassung nehmen') => click(name, sides()[n]);
const texts = async (id: string) => (await api.getDocument(id)).blocks.map((b) => ((b.content ?? []) as { text?: string }[]).map((c) => c.text ?? '').join(''));
/** Der Strich am Block, wie ihn der Stil an die Fläche des Blocks hängt. */
const marked = () => [...document.querySelectorAll('.wl-editor .bn-block[data-id]')].map((b) => b.getAttribute('data-id')!).filter((id) => [...document.querySelectorAll('.wl-editor style, style')].some((s) => s.textContent!.includes('var(--conflict)') && s.textContent!.includes(`[data-id="${id}"]`)));

describe('Block', () => {
  it('zeigt beide Fassungen mit Gerät, Zeitpunkt und Unterschied; die andere gewählt, steht sie im Editor, ohne Hinweis', async () => {
    const id = await note(api, [p('a', 'Milch und Brot'), p('b')]);
    await clash(api, id, { a: p('a', 'Milch und Käse') }, { a: p('a', 'Milch und Eier') });
    const e = (await openNote(api, id)).editor();
    expect([line(), marked()]).toEqual(['1 Stelle auf zwei Geräten geändertAnsehen', ['a']]);
    await click(/^Ansehen/);
    const [here, there] = sides();
    expect(here).toHaveTextContent(/^Fassung 1Dieses Gerät.*\d\d:\d\dWird gerade gezeigtMilch und EierDiese Fassung nehmen$/);
    expect(there).toHaveTextContent(/^Fassung 2Laptop.*\d\d:\d\dMilch und EierKäseDiese Fassung nehmen$/);
    expect([there.querySelector('ins')!.textContent, there.querySelector('del')!.textContent]).toEqual(['Käse', 'Eier']);
    expect(dialog()).toHaveTextContent('Die andere Fassung bleibt in der Historie.');
    await take(1);
    expect([e.text('a'), await texts(id), dialog(), line(), marked(), hint()]).toEqual(['Milch und Käse', ['Milch und Käse', 'b'], null, '', [], '']);
    // Eine Änderung von woanders meldet sich weiter, auch am selben Block.
    await foreign(api, id, (bs) => setText(bs, 'a', 'Milch und Eier'), 'Laptop');
    await pass(2000);
    expect(hint()).toBe('Auf Laptop geändert');
  });

  it('auch die gezeigte Fassung ist eine Wahl', async () => {
    const id = await note(api, [p('a')]);
    await clash(api, id, { a: p('a', 'dort') }, { a: p('a', 'hier') });
    await openNote(api, id);
    await click(/^Ansehen/);
    await take(0);
    expect([await texts(id), await api.syncConflicts(), dialog(), line(), hint()]).toEqual([['hier'], [], null, '', '']);
  });

  it('kommt mit der eigenen Wahl noch etwas von woanders, steht der Hinweis da', async () => {
    const id = await note(api, [p('a'), p('b')]);
    await clash(api, id, { a: p('a', 'dort') }, { a: p('a', 'hier') });
    const e = (await openNote(api, id)).editor();
    await click(/^Ansehen/);
    const resolve = api.syncResolveConflict;
    api.syncResolveConflict = async (v, uid) => {
      await resolve(v, uid);
      const { blocks } = await api.getDocument(id);
      setText(blocks, 'b', 'von dort');
      api.testing.foreignEdit(id, blocks, 'Laptop');
    };
    await take(1);
    await pass(2000);
    expect([e.text('a'), e.text('b'), hint()]).toEqual(['dort', 'von dort', 'Auf Laptop geändert']);
  });

  it('gelöscht: löschen oder behalten, die Kinder bleiben', async () => {
    for (const [n, name, left] of [[1, 'Block löschen', ['k', 'b']], [0, 'Block behalten', ['a', 'k', 'b']]] as const) {
      const id = await note(api, [p('a', 'a', p('k')), p('b')]);
      await clash(api, id, { a: null }, { a: p('a', 'hier') });
      const e = (await openNote(api, id)).editor();
      await click(/^Ansehen/);
      expect(dialog()).toHaveTextContent('Dieser Block wurde gelöscht und unabhängig davon geändert.');
      expect(dialog()).toHaveTextContent('Lösche den Block nur, wenn du die geänderte Fassung nicht mehr brauchst. Sie ist danach möglicherweise nicht mehr zu sehen.');
      expect(dialog()).not.toHaveTextContent('Historie');
      expect(sides().map((s) => within(s).getByRole('button').textContent)).toEqual(['Block behalten', 'Block löschen']);
      expect(sides()[1]).toHaveTextContent('Hier ist der Block gelöscht.');
      await take(n, name);
      expect([e.ids(), (await api.getDocument(id)).blocks.map((b) => b.id), hint(), dialog()]).toEqual([left, left, '', null]);
      cleanup();
    }
  });

  it('der einzige Block gelöscht: Der Editor ist leer, ohne Hinweis', async () => {
    const id = await note(api, [p('a')]);
    await clash(api, id, { a: null }, { a: p('a', 'hier') });
    const e = (await openNote(api, id)).editor();
    await click(/^Ansehen/);
    await take(1, 'Block löschen');
    expect([e.blocks().map((b) => b.content), (await api.getDocument(id)).blocks, hint()]).toEqual([[[]], [], '']);
  });

  it('nach „Behalten“ steht noch der andere Text zur Wahl, mit demselben Gerät an beiden', async () => {
    const id = await note(api, [p('a')]);
    await clash(api, id, { a: null }, { a: p('a', 'eins') }, 'Mac');
    await clash(api, id, { a: p('a', 'dort') }, { a: p('a', 'hier') });
    await openNote(api, id);
    await click(/^Ansehen/);
    // „Block löschen“ träfe auch den anderen Text: Er steht da, wählen lässt er sich erst danach.
    expect(sides().map((s) => within(s).queryByRole('button')?.textContent)).toEqual(['Block behalten', 'Block löschen', undefined]);
    expect(sides()[2]).toHaveTextContent(/^Fassung 3Laptop.*dort.*„Block löschen“ löscht sie mit\.$/);
    expect(dialog()).toHaveTextContent('Lösche den Block nur, wenn du keine der geänderten Fassungen mehr brauchst.');
    await take(0, 'Block behalten');
    expect(sides().map((s) => s.textContent!.includes('Dieses Gerät'))).toEqual([true, true]);
    expect(sides().map((s) => /Fassung (\d)/.exec(s.textContent!)![1])).toEqual(['1', '2']);
    await take(1);
    expect(await texts(id)).toEqual(['dort']);
  });

  it('weitergetippt: Der Strich bleibt, und der Dialog zeigt das Getippte', async () => {
    const id = await note(api, [p('a'), p('b')]);
    await clash(api, id, { a: p('a', 'dort') }, { a: p('a', 'hier') });
    const e = (await openNote(api, id)).editor();
    e.cursor('a');
    e.type(' weiter');
    await pass(3000);
    expect([marked(), line()]).toEqual([['a'], '1 Stelle auf zwei Geräten geändertAnsehen']);
    // Noch nicht gespeichert: Vor dem Öffnen ist es das.
    e.type(' und weiter');
    await click(/^Ansehen/);
    expect(sides()[0]).toHaveTextContent('hier weiter und weiter');
    await take(1);
    await pass(1000); // so lange nach der letzten Taste ändert sich der Text nicht
    expect(e.text('a')).toBe('dort');
  });

  it('Ungespeichertes und „Rückgängig“ in einem anderen Block überleben die Wahl', async () => {
    const id = await note(api, [p('a'), p('b')]);
    await clash(api, id, { a: p('a', 'dort') }, { a: p('a', 'hier') });
    const e = (await openNote(api, id)).editor();
    e.cursor('b');
    e.type('1');
    await click(/^Ansehen/);
    const save = api.saveDocument;
    api.saveDocument = async () => Promise.reject(new Error('voll'));
    await take(1);
    e.type('2');
    await pass(3000);
    api.saveDocument = save;
    expect([e.text('a'), e.text('b')]).toEqual(['dort', 'b12']);
    e.undo();
    expect([e.text('a'), e.text('b')]).toEqual(['dort', 'b']);
    e.redo();
    await pass(3000);
    e.type('3');
    await pass(3000);
    expect(await texts(id)).toEqual(['dort', 'b123']);
  });

  it('entsteht beim Tippen: Der Strich erscheint, ohne dass jemand nachfragt', async () => {
    const id = await note(api, [p('a'), p('b')]);
    const e = (await openNote(api, id)).editor();
    e.cursor('a');
    e.type('1');
    await foreign(api, id, (bs) => setText(bs, 'a', 'dort'), 'Laptop');
    await pass(200);
    e.type('2');
    await pass(5000);
    expect([e.text('a'), marked()]).toEqual(['a12', ['a']]);
    // Den Block gelöscht: Es gibt nichts mehr zu entscheiden.
    e.act((bn) => bn.removeBlocks(['a']));
    await pass(5000);
    expect([marked(), line()]).toEqual([[], '']);
  });

  it('getippt, während das Geladene noch wartet: Auch dieser Konflikt fällt auf', async () => {
    const id = await note(api, [p('a'), p('b')]);
    const e = (await openNote(api, id)).editor();
    e.cursor('a');
    // Nie eine Sekunde Pause: Übernommen wird erst am Ende.
    const get = api.getDocument;
    api.getDocument = async (...args) => {
      const d = await get(...args);
      e.type('x');
      return d;
    };
    await foreign(api, id, (bs) => setText(bs, 'a', 'dort'), 'Laptop').catch(() => {});
    await pass(100);
    api.getDocument = get;
    await pass(5000);
    expect((await api.syncConflicts(id)).length).toBe(1);
    expect(marked()).toEqual(['a']);
  });

  it('kommt an, während eine Speicherung läuft, und es wird weitergetippt: Der Strich erscheint trotzdem', async () => {
    const id = await note(api, [p('a'), p('b')]);
    const e = (await openNote(api, id)).editor();
    e.cursor('b');
    e.type('1');
    const save = api.saveDocument;
    let answer = () => {};
    api.saveDocument = async (...args) => {
      const r = await save(...args);
      await new Promise<void>((done) => (answer = done));
      return r;
    };
    await pass(850);
    api.saveDocument = save;
    // Gespeichert ist es, die Antwort steht aus.
    await foreign(api, id, (bs) => setText(bs, 'a', 'dort'), 'Laptop');
    await act(async () => answer());
    e.cursor('a');
    for (let i = 0; i < 12; i++) {
      e.type('x');
      await pass(300);
    }
    expect((await api.syncConflicts(id)).length).toBe(1);
    expect(marked()).toEqual(['a']);
  });

  it('der Strich öffnet den Dialog an seinem Block; daneben geklickt gehört dem Editor', async () => {
    const id = await note(api, [p('a'), p('b')]);
    await clash(api, id, { a: p('a', '1'), b: p('b', '1') }, { a: p('a', '2'), b: p('b', '2') });
    await openNote(api, id);
    const content = document.querySelector('.wl-editor .bn-block[data-id="b"] > .bn-block-content')!;
    content.getBoundingClientRect = () => ({ left: 0, right: 100, top: 0, bottom: 20 }) as DOMRect;
    fireEvent.click(content, { clientX: 50 });
    await pass(100);
    expect(dialog()).toBeNull();
    fireEvent.click(content, { clientX: 110 });
    await pass(100);
    expect(dialog()).toHaveTextContent('2 von 2 · Absatz');
  });

  it('der Strich steht nicht im Inhalt', async () => {
    const id = await note(api, [p('a'), p('b')]);
    const e = (await openNote(api, id)).editor();
    const html = e.dom.innerHTML;
    await act(() => clash(api, id, { a: p('a', 'dort') }, { a: p('a', 'hier') }));
    await act(async () => api.emit('documents-changed'));
    await pass(2000);
    expect(marked()).toEqual(['a']);
    expect(line()).not.toBe('');
    expect(e.dom.innerHTML).toBe(html.replace('>a<', '>hier<'));
  });
});

describe('Titel und Person', () => {
  it('Titel', async () => {
    const id = await note(api, [p('a')], 'Alt');
    await titleClash(api, id, 'Von dort', 'Von hier');
    await openNote(api, id);
    const title = screen.getByLabelText<HTMLInputElement>('Titel');
    expect(marked()).toEqual([]);
    await click('Titel: Fassung wählen');
    expect(dialog()).toHaveTextContent('Der andere Titel ist danach nicht mehr zu sehen.');
    expect(sides()[1].querySelector('ins')!.textContent).toBe('dort');
    await take(1);
    expect([title.value, (await api.getDocument(id)).title, hint(), dialog()]).toEqual(['Von dort', 'Von dort', '', null]);
    expect(title).toHaveFocus();
    await act(async () => api.testing.foreignTitle(id, 'Noch einer', 'Laptop'));
    await pass(100);
    expect(hint()).toBe('Auf Laptop geändert');
  });

  describe('ein eben getippter Titel wird vor der Wahl gespeichert', () => {
    const typed = async () => {
      const id = await note(api, [p('a')], 'Alt');
      await titleClash(api, id, 'Von dort', 'Von hier');
      const view = await openNote(api, id);
      const title = screen.getByLabelText<HTMLInputElement>('Titel');
      const enter = (value: string) => fireEvent.change(title, { target: { value } });
      return { id, title, enter, ...view };
    };
    const stored = async (id: string) => (await api.getDocument(id)).title;

    it('sofort geöffnet: Er steht im Dialog und ist gespeichert', async () => {
      const { id, enter } = await typed();
      enter('Eben getippt');
      await click(/^Ansehen/);
      expect([sides()[0].querySelector('.wl-conflict__text')!.textContent, await stored(id)]).toEqual(['Eben getippt', 'Eben getippt']);
    });

    it('langsam: Zur Wahl steht erst etwas, wenn er gespeichert ist', async () => {
      const { id, enter } = await typed();
      const save = api.setTitle;
      let go = () => {};
      api.setTitle = async (...args) => {
        await new Promise<void>((done) => (go = done));
        return save(...args);
      };
      enter('Eben getippt');
      await click(/^Ansehen/);
      await pass(5000);
      expect([dialog()!.textContent!.includes('Lädt …'), await stored(id)]).toEqual([true, 'Von hier']);
      await act(async () => go());
      await pass(100);
      expect(sides()[0].querySelector('.wl-conflict__text')).toHaveTextContent('Eben getippt');
    });

    it('scheitert es, gibt es keine Wahl, und er bleibt stehen', async () => {
      const { id, title, enter, errors } = await typed();
      const save = api.setTitle;
      api.setTitle = async () => Promise.reject(new Error('voll'));
      enter('Eben getippt');
      await click(/^Ansehen/);
      expect([dialog(), title.value]).toEqual([null, 'Eben getippt']);
      expect(errors.at(-1)).toMatch(/^Deine letzte Eingabe ließ sich nicht speichern/);
      api.setTitle = save;
      await click(/^Ansehen/);
      expect([sides()[0].textContent!.includes('Eben getippt'), await stored(id)]).toEqual([true, 'Eben getippt']);
    });
  });

  it('halb getippter Geburtstag: Nach der Wahl steht der gewählte da; scheitert sie, bleibt das Getippte', async () => {
    const id = await personClash(api, { birthday: '1980-12-06' }, { birthday: '1980-12-07' });
    await openPerson(api, id);
    type('Geburtstag', '7.1');
    await click('Geburtstag: Fassung wählen');
    vi.spyOn(api, 'syncResolveConflict').mockRejectedValueOnce(new Error('voll'));
    await take(1);
    expect(field('Geburtstag').value).toBe('7.1');
    await take(1);
    await pass(1500);
    expect([field('Geburtstag').value, (await api.getPerson(id)).birthday, hint()]).toEqual(['6.12.1980', '1980-12-06', '']);
  });

  it('Personenfeld, Liste und Geburtstag', async () => {
    const id = await personClash(
      api,
      { company: 'Dort GmbH', phones: [{ label: 'Mobil', value: '1' }], birthday: '1980-12-06', note: 'n1' },
      { company: 'Hier GmbH', phones: [{ label: 'Mobil', value: '2' }], birthday: '1980-12-07', note: 'n2' },
    );
    await openPerson(api, id);
    expect(line()).toBe('4 Stellen auf zwei Geräten geändertAnsehen');
    await click('Telefon: Fassung wählen');
    expect(dialog()).toHaveTextContent('Telefon');
    expect(sides()[1]).toHaveTextContent('Mobil: 21');
    expect(dialog()).toHaveTextContent('Der Verlauf nennt hier nur, dass sich etwas geändert hat.');
    await click('Schließen');
    await click('Geburtstag: Fassung wählen');
    expect(sides().map((s) => s.querySelector('.wl-conflict__text')!.textContent)).toEqual(['7.12.1980', '7.12.19806.12.1980']);
    await click('Schließen');
    await click('Firma: Fassung wählen');
    expect(dialog()).toHaveTextContent('Die andere Fassung bleibt im Verlauf der Person.');
    await take(1);
    // Weiter mit dem nächsten Feld.
    expect(dialog()).toHaveTextContent('von 3');
    await click('Schließen');
    expect([field('Firma').value, (await api.getPerson(id)).company, hint()]).toEqual(['Dort GmbH', 'Dort GmbH', '']);
    expect(field('Firma')).toHaveFocus();
    await act(async () => api.testing.foreignPerson(id, { company: 'Neu' }, 'Laptop'));
    await pass(1500);
    expect(hint()).toBe('Auf Laptop geändert');
  });

  it('eine Eingabe in einem anderen Feld wird vorher gespeichert; scheitert das, gibt es keine Wahl', async () => {
    const id = await personClash(api, { company: 'Dort' }, { company: 'Hier' });
    const { errors } = await openPerson(api, id);
    const save = api.updatePerson;
    api.updatePerson = async () => Promise.reject(new Error('voll'));
    type('Notiz', 'wichtig');
    await click('Firma: Fassung wählen');
    expect(dialog()).toBeNull();
    expect(errors.at(-1)).toMatch(/^Deine letzte Eingabe ließ sich nicht speichern/);
    expect(field('Notiz').value).toBe('wichtig');
    api.updatePerson = save;
    await click('Firma: Fassung wählen');
    await take(1);
    expect([(await api.getPerson(id)).note, field('Notiz').value, field('Firma').value]).toEqual(['wichtig', 'wichtig', 'Dort']);
  });

  it('ohne Konflikt fragt weder Tippen noch Speichern nach', async () => {
    const id = await personClash(api, { company: 'Dort' }, { company: 'Dort' });
    const asked = vi.spyOn(api, 'syncConflicts');
    await openPerson(api, id);
    expect(asked).toHaveBeenCalledTimes(1);
    for (const v of ['a', 'ab', 'abc']) {
      type('Notiz', v);
      await pass(3000);
    }
    expect(asked).toHaveBeenCalledTimes(1);
    expect([line(), document.querySelector('.wl-conflict-pick')]).toEqual(['', null]);
  });

  it('beim Tippen entstanden: Der Knopf erscheint', async () => {
    const id = await personClash(api, {}, {});
    await openPerson(api, id);
    type('Firma', 'Hier');
    await act(async () => api.testing.foreignPerson(id, { company: 'Dort' }, 'Laptop'));
    await pass(3000);
    expect(screen.getByRole('button', { name: 'Firma: Fassung wählen' })).toBeInTheDocument();
  });
});

describe('Dialog', () => {
  const three = async () => {
    const id = await note(api, [p('a'), p('b'), p('c')], 'Alt');
    await clash(api, id, { a: p('a', '1'), b: p('b', '1') }, { a: p('a', '2'), b: p('b', '2') });
    await titleClash(api, id, 'T1', 'T2');
    return id;
  };

  it('mehrere: blättern, nach jeder Wahl weiter, nach der letzten zu', async () => {
    const id = await three();
    const e = (await openNote(api, id)).editor();
    await click(/^Ansehen/);
    const at = () => within(dialog()!).getByRole('status').textContent;
    expect(at()).toBe('1 von 3 · Titel');
    expect(screen.getByRole('button', { name: 'Zurück' , description: '' })).toBeDefined();
    const nav = (name: string) => within(dialog()!).getByRole('button', { name });
    expect(nav('Zurück')).toBeDisabled();
    fireEvent.click(nav('Weiter'));
    fireEvent.click(nav('Weiter'));
    expect(at()).toBe('3 von 3 · Absatz');
    expect(sides()[0]).toHaveTextContent('Fassung 1');
    expect(nav('Weiter')).toBeDisabled();
    expect(screen.getByRole('heading', { name: 'Auf zwei Geräten geändert' })).toHaveFocus();
    fireEvent.click(nav('Zurück'));
    expect(at()).toBe('2 von 3 · Absatz');
    await take(1);
    expect(at()).toBe('Übernommen. Noch 2 Stellen sind zu entscheiden. 2 von 2 · Absatz');
    expect(screen.getByRole('heading', { name: 'Auf zwei Geräten geändert' })).toHaveFocus();
    await take(1);
    expect(at()).toBe('Übernommen. Noch eine Stelle ist zu entscheiden. Titel');
    await take(0);
    expect([dialog(), line(), e.text('a'), e.text('b'), (await api.getDocument(id)).title]).toEqual([null, '', '1', '1', 'T2']);
  });

  it('Escape schließt, ohne zu wählen; der Fokus geht zurück', async () => {
    const id = await three();
    await openNote(api, id);
    await click('Titel: Fassung wählen');
    expect(dialog()).toHaveTextContent('1 von 3');
    const outside = vi.fn();
    window.addEventListener('keydown', outside);
    fireEvent.keyDown(document.activeElement!, { key: 'Escape' });
    window.removeEventListener('keydown', outside);
    await pass(0);
    expect([dialog(), outside.mock.calls.length, (await api.syncConflicts(id)).length]).toEqual([null, 0, 3]);
    expect(screen.getByRole('button', { name: 'Titel: Fassung wählen' })).toHaveFocus();
  });

  it('Tab bleibt im Dialog', async () => {
    const id = await three();
    await openNote(api, id);
    await click(/^Ansehen/);
    const buttons = within(dialog()!).getAllByRole('button').filter((b) => !(b as HTMLButtonElement).disabled);
    fireEvent.keyDown(document.activeElement!, { key: 'Tab', shiftKey: true });
    expect(buttons.at(-1)).toHaveFocus();
    fireEvent.keyDown(document.activeElement!, { key: 'Tab' });
    expect(buttons[0]).toHaveFocus();
    fireEvent.keyDown(document.activeElement!, { key: 'Tab', shiftKey: true });
    expect(buttons.at(-1)).toHaveFocus();
  });

  it('nach der letzten Wahl ist der Knopf weg: Der Fokus geht in den Text', async () => {
    const id = await note(api, [p('a')]);
    await clash(api, id, { a: p('a', 'dort') }, { a: p('a', 'hier') });
    const e = (await openNote(api, id)).editor();
    await click(/^Ansehen/);
    await take(1);
    expect(e.dom).toHaveFocus();
  });

  it('dort schon entschieden: sagt es, und macht mit dem Übrigen weiter oder schließt', async () => {
    const id = await three();
    const { errors } = await openNote(api, id);
    await click(/^Ansehen/);
    fireEvent.click(within(dialog()!).getByRole('button', { name: 'Weiter' }));
    const v = (await api.syncConflicts(id))[1];
    await api.syncResolveConflict(v, v.sides[1].uid);
    await take(0);
    expect(within(dialog()!).getByRole('alert')).toHaveTextContent('Das ist schon entschieden.');
    expect(dialog()).toHaveTextContent('2 von 2');
    expect((await texts(id))[0]).toBe('1');
    api.testing.decidedThere(id);
    await take(0);
    expect([dialog(), errors.at(-1)]).toEqual([null, 'Das ist schon entschieden.']);
  });

  it('inzwischen geändert: zeigt den neuen Stand und wählt nichts', async () => {
    const id = await note(api, [task('a')]);
    await clash(api, id, { a: task('a', 'dort') }, { a: task('a', 'hier') });
    await openNote(api, id);
    await click(/^Ansehen/);
    await act(async () => api.testing.foreignEdit(id, [task('a', 'hier', true)], 'Mac'));
    await pass(2000);
    // Was dasteht, ändert sich nicht von selbst.
    expect(sides()[0]).toHaveTextContent('Dieses Gerät');
    await take(1);
    expect(within(dialog()!).getByRole('alert')).toHaveTextContent('Hier hat sich inzwischen etwas geändert. Bitte noch einmal ansehen.');
    expect(sides()[0]).toHaveTextContent('Mac');
    expect(await texts(id)).toEqual(['hier']);
  });

  it('lädt beim Öffnen frisch, auch wenn von der Änderung noch nichts gemeldet ist', async () => {
    const id = await note(api, [p('a')]);
    await clash(api, id, { a: p('a', 'dort') }, { a: p('a', 'hier') });
    await openNote(api, id);
    const { views, fresh } = { views: await api.syncConflicts(id), fresh: structuredClone(await api.syncConflicts(id)) };
    fresh[0].sides[1].device = 'Mac';
    vi.spyOn(api, 'syncConflicts').mockResolvedValueOnce(fresh);
    await click(/^Ansehen/);
    expect([views[0].sides[1].device, sides()[1].textContent!.includes('Mac')]).toEqual(['Laptop', true]);
  });

  it('ein anderer Fehler steht da, und die nächste Wahl geht; doppelt gesendet wird nichts', async () => {
    const id = await note(api, [p('a')]);
    await clash(api, id, { a: p('a', 'dort') }, { a: p('a', 'hier') });
    await openNote(api, id);
    await click(/^Ansehen/);
    const resolve = vi.spyOn(api, 'syncResolveConflict').mockRejectedValueOnce(new Error('Datenbank gesperrt'));
    await take(1);
    expect(within(dialog()!).getByRole('alert')).toHaveTextContent('Das hat nicht geklappt: Datenbank gesperrt');
    const button = within(sides()[1]).getByRole('button');
    fireEvent.click(button);
    fireEvent.click(button);
    fireEvent.click(within(sides()[0]).getByRole('button'));
    await pass(200);
    expect(resolve).toHaveBeenCalledTimes(2);
    expect([dialog(), await texts(id)]).toEqual([null, ['dort']]);
  });

  it('lässt sich die Notiz nicht speichern, gibt es keine Wahl, und die Eingabe bleibt', async () => {
    const id = await note(api, [p('a'), p('b')]);
    await clash(api, id, { a: p('a', 'dort') }, { a: p('a', 'hier') });
    const { errors, editor } = await openNote(api, id);
    const e = editor();
    e.cursor('a');
    e.type('!');
    const save = api.saveDocument;
    api.saveDocument = async () => Promise.reject(new Error('voll'));
    await click(/^Ansehen/);
    expect([dialog(), e.text('a')]).toEqual([null, 'hier!']);
    expect(errors.at(-1)).toMatch(/^Deine letzte Eingabe ließ sich nicht speichern/);
    expect(screen.getByRole('button', { name: /^Ansehen/ })).toHaveFocus();
    api.saveDocument = save;
    await click(/^Ansehen/);
    expect(sides()[0]).toHaveTextContent('hier!');
  });

  it('folgt der Notiz: erst der Titel, dann die Blöcke von oben nach unten', async () => {
    const id = await note(api, [p('z'), p('m', 'm', p('b')), p('a')], 'Alt');
    const all = (s: string) => Object.fromEntries(['z', 'm', 'b', 'a'].map((k) => [k, p(k, `${k}${s}`)]));
    await clash(api, id, all('1'), all('2'));
    await titleClash(api, id, 'T1', 'T2');
    expect((await api.syncConflicts()).map((v) => v.conflict.target)).toEqual(['title', 'z', 'm', 'b', 'a']);
  });

  it('langsames Speichern: „Lädt …“; Escape schließt, nichts ist gewählt, die Eingabe bleibt', async () => {
    const id = await note(api, [p('a'), p('b')]);
    await clash(api, id, { a: p('a', 'dort') }, { a: p('a', 'hier') });
    const { errors, editor } = await openNote(api, id);
    const e = editor();
    e.cursor('b');
    e.type('!');
    const save = api.saveDocument;
    let go = () => {};
    api.saveDocument = async (...args) => {
      await new Promise<void>((done) => (go = done));
      return save(...args);
    };
    await click(/^Ansehen/);
    expect(dialog()).toHaveTextContent('Lädt …');
    expect(within(dialog()!).queryByRole('list')).toBeNull();
    expect(screen.getByRole('heading', { name: 'Auf zwei Geräten geändert' })).toHaveFocus();
    fireEvent.keyDown(document.activeElement!, { key: 'Escape' });
    await pass(0);
    expect(dialog()).toBeNull();
    expect(screen.getByRole('button', { name: /^Ansehen/ })).toHaveFocus();
    // Noch einmal geöffnet, bevor das erste fertig ist: Es bleibt bei einem Dialog mit dem neuen Stand.
    await click(/^Ansehen/);
    expect(dialog()).toHaveTextContent('Lädt …');
    await act(async () => go());
    await pass(100);
    expect(sides()).toHaveLength(2);
    fireEvent.keyDown(document.activeElement!, { key: 'Escape' });
    await pass(3000);
    expect([dialog(), errors, await texts(id), (await api.syncConflicts(id)).length]).toEqual([null, [], ['hier', 'b!'], 1]);
  });

  it('nach dem Schließen mitten im Laden meldet auch ein Fehler nichts mehr', async () => {
    const id = await note(api, [p('a')]);
    await clash(api, id, { a: p('a', 'dort') }, { a: p('a', 'hier') });
    const { errors } = await openNote(api, id);
    let fail = (_: Error) => {};
    vi.spyOn(api, 'syncConflicts').mockImplementationOnce(() => new Promise((_, no) => (fail = no)));
    await click(/^Ansehen/);
    fireEvent.keyDown(document.activeElement!, { key: 'Escape' });
    await pass(100);
    await act(async () => fail(new Error('kaputt')));
    await pass(200);
    expect([dialog(), errors]).toEqual([null, []]);
  });

  it('nach dem Schließen mitten im Laden geht der Dialog nicht von selbst wieder auf', async () => {
    const id = await note(api, [p('a')]);
    await clash(api, id, { a: p('a', 'dort') }, { a: p('a', 'hier') });
    const onCover = vi.fn();
    await openNote(api, id, { onCover });
    const list = await api.syncConflicts(id);
    let answer = (_: typeof list) => {};
    vi.spyOn(api, 'syncConflicts').mockImplementationOnce(() => new Promise((done) => (answer = done)));
    await click(/^Ansehen/);
    expect(onCover.mock.calls).toEqual([[true]]);
    await click('Schließen');
    expect(onCover.mock.calls).toEqual([[true], [false]]);
    await act(async () => answer(list));
    await pass(100);
    expect([dialog(), onCover.mock.calls.length]).toEqual([null, 2]);
  });

  it('zweimal schnell geklickt: ein Dialog, einmal gespeichert und geladen', async () => {
    const id = await note(api, [p('a')]);
    await clash(api, id, { a: p('a', 'dort') }, { a: p('a', 'hier') });
    const onCover = vi.fn();
    await openNote(api, id, { onCover });
    const asked = vi.spyOn(api, 'syncConflicts');
    const button = screen.getByRole('button', { name: /^Ansehen/ });
    fireEvent.click(button);
    fireEvent.click(button);
    await pass(200);
    expect([asked.mock.calls.length, onCover.mock.calls]).toEqual([1, [[true]]]);
    expect(screen.getAllByRole('dialog')).toHaveLength(1);
  });

  it('ein überholtes Laden ändert nichts mehr, weder nach einem neueren noch nach dem Öffnen', async () => {
    const id = await note(api, [p('a')]);
    await openNote(api, id);
    await act(() => clash(api, id, { a: p('a', 'dort') }, { a: p('a', 'hier') }));
    await act(async () => api.emit('documents-changed'));
    await pass(2000);
    const open = await api.syncConflicts(id);
    const real = api.syncConflicts;
    let late = (_: typeof open) => {};
    const slow = () => vi.spyOn(api, 'syncConflicts').mockImplementationOnce(() => new Promise((done) => (late = done)));
    // Zwei Ladevorgänge, der ältere antwortet zuletzt.
    slow();
    await act(async () => api.emit('documents-changed'));
    await pass(100);
    await act(async () => api.emit('documents-changed'));
    await pass(100);
    await act(async () => late([]));
    expect(marked()).toEqual(['a']);
    // Eines ist unterwegs, da lädt der Dialog neuer.
    api.syncConflicts = real;
    slow();
    await act(async () => api.emit('documents-changed'));
    await pass(100);
    await click(/^Ansehen/);
    await act(async () => late([]));
    expect([sides().length, marked()]).toEqual([2, ['a']]);
  });

  it('die Ansicht verschwindet mit offenem Dialog: Die App ist wieder frei', async () => {
    const id = await note(api, [p('a')]);
    await clash(api, id, { a: p('a', 'dort') }, { a: p('a', 'hier') });
    const onCover = vi.fn();
    const { unmount } = await openNote(api, id, { onCover });
    await click(/^Ansehen/);
    expect(onCover).toHaveBeenLastCalledWith(true);
    unmount();
    expect(onCover).toHaveBeenLastCalledWith(false);
  });

  it('auch das eigene Fenster einer Notiz ist unter dem Dialog gesperrt', async () => {
    await import('../editor/Editor');
    const id = await note(api, [p('a')]);
    await clash(api, id, { a: p('a', 'dort') }, { a: p('a', 'hier') });
    render(<DocWindow api={noteWindowApi(api)} id={id} onClose={() => {}} />);
    await pass(100);
    await click(/^Ansehen/);
    const page = document.querySelector('.wl-docwindow')!;
    expect([page.hasAttribute('inert'), dialog()!.closest('[inert]')]).toEqual([true, null]);
    await click('Schließen', dialog()!);
    expect(page).not.toHaveAttribute('inert');
  });

  it('auch auf Englisch', async () => {
    setLang('en');
    const id = await note(api, [task('a')]);
    await clash(api, id, { a: { ...task('a'), props: { ...p('a').props, checked: false, textColor: 'blue' } } }, { a: { ...task('a'), props: { ...p('a').props, checked: false, textColor: 'red' } } });
    await openNote(api, id);
    await click(/^View/);
    const d = screen.getByRole('dialog', { name: 'Changed on two devices' });
    expect(d).toHaveTextContent('This device');
    expect(d).toHaveTextContent('Text color: Red');
    expect(d).toHaveTextContent('Text color: Blue');
    expect(within(d).getAllByRole('button', { name: 'Use this version' })).toHaveLength(2);
  });
});

describe('Mehrere eigene Wahlen kurz nacheinander', () => {
  /** Hält auf, was die Ansicht nach einer Wahl lädt, bis alles gewählt ist. */
  const hold = <K extends 'getDocument' | 'getPerson'>(name: K) => {
    const real = api[name] as (...args: unknown[]) => Promise<unknown>;
    let free = () => {};
    const gate = new Promise<void>((done) => (free = done));
    (api as unknown as Record<string, unknown>)[name] = async (...args: unknown[]) => {
      await gate;
      return real(...args);
    };
    return async () => {
      (api as unknown as Record<string, unknown>)[name] = real;
      free();
      await pass(2500);
    };
  };

  it('zwei Blöcke: kein Hinweis; eine Änderung von dort danach meldet sich', async () => {
    const id = await note(api, [p('a'), p('b')]);
    await clash(api, id, { a: p('a', 'a1'), b: p('b', 'b1') }, { a: p('a', 'a2'), b: p('b', 'b2') });
    const e = (await openNote(api, id)).editor();
    await click(/^Ansehen/);
    const release = hold('getDocument');
    await take(1);
    await take(1);
    await release();
    expect([e.text('a'), e.text('b'), hint()]).toEqual(['a1', 'b1', '']);
    await foreign(api, id, (bs) => setText(bs, 'a', 'a2'), 'Laptop');
    await pass(2000);
    expect(hint()).toBe('Auf Laptop geändert');
    // Die eigene Wahl ist erledigt: Kommt derselbe Text noch einmal, ist er von dort.
    await pass(8000);
    expect(hint()).toBe('');
    await foreign(api, id, (bs) => setText(bs, 'a', 'a1'), 'Laptop');
    await pass(2000);
    expect(hint()).toBe('Auf Laptop geändert');
  });

  it('Titel und Block: kein Hinweis; kommt noch etwas anderes mit, doch', async () => {
    for (const more of [false, true]) {
      const id = await note(api, [p('a'), p('b')], 'Alt');
      await clash(api, id, { a: p('a', 'a1') }, { a: p('a', 'a2') });
      await titleClash(api, id, 'T1', 'T2');
      const e = (await openNote(api, id)).editor();
      await click(/^Ansehen/);
      // Einmal der Titel zuerst, einmal der Block.
      if (more) fireEvent.click(within(dialog()!).getByRole('button', { name: 'Weiter' }));
      const release = hold('getDocument');
      await take(1);
      await take(1);
      await release();
      expect([e.text('a'), screen.getByLabelText<HTMLInputElement>('Titel').value, hint()]).toEqual(['a1', 'T1', '']);
      if (more) {
        // Der eigene Titel ist erledigt: Kommt er später noch einmal von dort, ist es deren Änderung.
        await act(async () => api.testing.foreignTitle(id, 'Anders', 'Laptop'));
        await pass(8000);
        expect(hint()).toBe('');
        await act(async () => api.testing.foreignTitle(id, 'T1', 'Laptop'));
        await pass(100);
        expect(hint()).toBe('Auf Laptop geändert');
      }
      cleanup();
    }
  });

  it('zwei Personenfelder, und eine leere Zeile daneben: kein Hinweis; eine Änderung von dort dabei schon', async () => {
    for (const more of [false, true]) {
      const phones = (value: string) => [{ label: 'Mobil', value }];
      const id = await personClash(api, { company: 'Dort', phones: phones('1') }, { company: 'Hier', phones: phones('2') });
      await openPerson(api, id);
      fireEvent.click(screen.getByRole('button', { name: '+ Telefon' }));
      await click(/^Ansehen/);
      const release = hold('getPerson');
      await take(1);
      await take(1);
      if (more) await act(async () => api.testing.foreignPerson(id, { note: 'von dort' }, 'Laptop'));
      await release();
      expect([field('Firma').value, hint()]).toEqual(['Dort', more ? 'Auf Laptop geändert' : '']);
      expect(document.querySelectorAll('[data-field="phones"] .wl-row, [data-field="phones"] input[aria-label*="2"]').length).toBeGreaterThan(0);
      cleanup();
    }
  });

  it('überholt: Kommt vor der eigenen Wahl etwas Neueres an, ist sie erledigt und verschweigt später nichts', async () => {
    // Block, Titel und Personenfeld: gewählt, aber zu sehen ist nur noch, was danach von dort kam.
    const later = async (change: () => void) => {
      const [resolve, getPerson] = [api.syncResolveConflict, api.getPerson];
      // Geladen ist die Person erst, wenn beides angekommen ist.
      api.getPerson = async (id) => (await new Promise((done) => setTimeout(done, 20)), getPerson(id));
      api.syncResolveConflict = async (v, uid) => {
        await resolve(v, uid);
        change();
      };
      await click(/^Ansehen/);
      await take(1);
      await pass(2500);
      Object.assign(api, { syncResolveConflict: resolve, getPerson });
      expect(hint()).toBe('Auf Laptop geändert');
      await pass(8000);
      expect(hint()).toBe('');
    };
    const id = await note(api, [p('a')], 'Alt');
    await clash(api, id, { a: p('a', 'dort') }, { a: p('a', 'hier') });
    await openNote(api, id);
    await later(() => api.testing.foreignEdit(id, [p('a', 'neuer')], 'Laptop'));
    await foreign(api, id, (bs) => setText(bs, 'a', 'dort'), 'Laptop');
    await pass(2000);
    expect(hint()).toBe('Auf Laptop geändert');
    cleanup();

    const titled = await note(api, [p('a')], 'Alt');
    await titleClash(api, titled, 'T1', 'T2');
    await openNote(api, titled);
    await later(() => api.testing.foreignTitle(titled, 'Neuer', 'Laptop'));
    await act(async () => api.testing.foreignTitle(titled, 'T1', 'Laptop'));
    await pass(200);
    expect(hint()).toBe('Auf Laptop geändert');
    cleanup();

    const person = await personClash(api, { company: 'Dort' }, { company: 'Hier' });
    await openPerson(api, person);
    await later(() => api.testing.foreignPerson(person, { company: 'Neuer' }, 'Laptop'));
    await act(async () => api.testing.foreignPerson(person, { company: 'Dort' }, 'Laptop'));
    await pass(1500);
    expect(hint()).toBe('Auf Laptop geändert');
  });

  it('geladen, bevor die Wahl galt: Sie ist noch nicht überholt und erscheint ohne Hinweis', async () => {
    const id = await note(api, [p('a'), p('b')], 'Alt');
    await clash(api, id, { a: p('a', 'dort') }, { a: p('a', 'hier') });
    await titleClash(api, id, 'T1', 'T2');
    const e = (await openNote(api, id)).editor();
    for (const n of [1, 2]) {
      await click(/^Ansehen/);
      const get = api.getDocument;
      let free = () => {};
      const gate = new Promise<void>((done) => (free = done));
      api.getDocument = async (...args) => {
        const old = await get(...args);
        await gate;
        return old;
      };
      await act(async () => api.emit('documents-changed')); // lädt jetzt den Stand vor der Wahl
      await pass(50);
      await take(1);
      api.getDocument = get;
      free();
      await pass(2500);
      expect([n, hint()]).toEqual([n, '']);
      if (dialog()) await click('Schließen');
    }
    expect([screen.getByLabelText<HTMLInputElement>('Titel').value, e.text('a')]).toEqual(['T1', 'dort']);
  });

  it('erscheint zwischen Klick und Wahl etwas anderes von dort, bleibt die Wahl vorgemerkt', async () => {
    const id = await note(api, [p('a'), p('b')]);
    await clash(api, id, { a: p('a', 'dort') }, { a: p('a', 'hier') });
    const e = (await openNote(api, id)).editor();
    await click(/^Ansehen/);
    const resolve = api.syncResolveConflict;
    let free = () => {};
    const gate = new Promise<void>((done) => (free = done));
    api.syncResolveConflict = async (v, uid) => (await gate, resolve(v, uid));
    fireEvent.click(within(sides()[1]).getByRole('button'));
    await foreign(api, id, (bs) => setText(bs, 'b', 'von dort'), 'Laptop');
    await pass(2000);
    expect([e.text('a'), e.text('b'), hint()]).toEqual(['hier', 'von dort', 'Auf Laptop geändert']);
    await pass(8000);
    free();
    await pass(2500);
    expect([e.text('a'), hint()]).toEqual(['dort', '']);
  });

  it('ein Personenfeld: Die erledigte Wahl verschweigt denselben Wert von dort nicht noch einmal', async () => {
    const id = await personClash(api, { company: 'Dort' }, { company: 'Hier' });
    await openPerson(api, id);
    await click(/^Ansehen/);
    await take(1);
    await pass(1500);
    expect([field('Firma').value, hint()]).toEqual(['Dort', '']);
    type('Firma', 'Eigenes');
    await pass(3000);
    await act(async () => (document.activeElement as HTMLElement).blur());
    await act(async () => api.testing.foreignPerson(id, { company: 'Dort' }, 'Laptop'));
    await pass(1500);
    expect([field('Firma').value, hint()]).toEqual(['Dort', 'Auf Laptop geändert']);
  });

  it('halb getippter Geburtstag: Ist die Wahl schon geladen, bevor sie bestätigt ist, erscheint sie danach', async () => {
    const id = await personClash(api, { birthday: '1980-12-06' }, { birthday: '1980-12-07' });
    await openPerson(api, id);
    type('Geburtstag', '7.1');
    await click('Geburtstag: Fassung wählen');
    const resolve = api.syncResolveConflict;
    let free = () => {};
    const gate = new Promise<void>((done) => (free = done));
    api.syncResolveConflict = async (v, uid) => (await resolve(v, uid), gate);
    await take(1);
    await pass(2000);
    expect(field('Geburtstag').value).toBe('7.1');
    free();
    await pass(50);
    expect(field('Geburtstag').value).toBe('6.12.1980');
  });

  it('eine gescheiterte Wahl zählt nicht: Kommt derselbe Text von dort, meldet er sich', async () => {
    const id = await note(api, [p('a')], 'Alt');
    await clash(api, id, { a: p('a', 'dort') }, { a: p('a', 'hier') });
    await openNote(api, id);
    await click(/^Ansehen/);
    vi.spyOn(api, 'syncResolveConflict').mockRejectedValueOnce(new Error('voll'));
    await take(1);
    await click('Schließen');
    await foreign(api, id, (bs) => setText(bs, 'a', 'dort'), 'Laptop');
    await pass(2000);
    expect(hint()).toBe('Auf Laptop geändert');
  });

  it('mit der Wahl kommt dort verschoben an: Das ist eine Änderung von dort', async () => {
    const id = await note(api, [p('a'), p('b'), p('c')]);
    await clash(api, id, { a: p('a', 'dort') }, { a: p('a', 'hier') });
    await openNote(api, id);
    await click(/^Ansehen/);
    const release = hold('getDocument');
    await take(1);
    await release();
    expect(hint()).toBe('');
    cleanup();
    const other = await note(api, [p('a'), p('b'), p('c')]);
    await clash(api, other, { a: p('a', 'dort') }, { a: p('a', 'hier') });
    const f = (await openNote(api, other)).editor();
    await click(/^Ansehen/);
    const resolve = api.syncResolveConflict;
    api.syncResolveConflict = async (v, uid) => {
      await resolve(v, uid);
      const { blocks } = await api.getDocument(other);
      // Eingerückt: dieselben Blöcke in derselben Folge.
      api.testing.foreignEdit(other, [blocks[0], { ...blocks[1], children: [blocks[2]] }], 'Laptop');
    };
    await take(1);
    await pass(2000);
    expect([(await api.getDocument(other)).blocks.length, f.text('a'), hint()]).toEqual([2, 'dort', 'Auf Laptop geändert']);
  });
});

describe('Was danach noch zu sehen ist', () => {
  const footer = async (kind: 'title' | 'company' | 'phones') => {
    const id = kind === 'title' ? await note(api, [p('a')], 'Alt') : await personClash(api, { company: 'A', phones: [{ label: '', value: '1' }] }, { company: 'B', phones: [{ label: '', value: '2' }] });
    if (kind === 'title') await titleClash(api, id, 'T1', 'T2');
    const v = (await api.syncConflicts(id)).find((x) => x.conflict.target === kind)!;
    return [afterwards(v), afterwards({ ...v, sides: [...v.sides, { ...v.sides[1], uid: 'dritte' }] })];
  };
  it('bei drei Fassungen in der Mehrzahl', async () => {
    expect(await footer('title')).toEqual(['Der andere Titel ist danach nicht mehr zu sehen.', 'Die anderen Titel sind danach nicht mehr zu sehen.']);
    expect(await footer('company')).toEqual(['Die andere Fassung bleibt im Verlauf der Person.', 'Die anderen Fassungen bleiben im Verlauf der Person.']);
    expect(await footer('phones')).toEqual([
      'Die andere Fassung ist danach nicht mehr zu sehen: Der Verlauf nennt hier nur, dass sich etwas geändert hat.',
      'Die anderen Fassungen sind danach nicht mehr zu sehen: Der Verlauf nennt hier nur, dass sich etwas geändert hat.',
    ]);
  });
});

describe('Derselbe Text', () => {
  const view = async (there: BlockJson, here: BlockJson, start: BlockJson = p('a')) => {
    const id = await note(api, [start]);
    await clash(api, id, { a: there }, { a: here });
    const [v] = await api.syncConflicts(id);
    return sideViews(v);
  };
  const notes = async (...args: Parameters<typeof view>) => (await view(...args)).map((s) => s.notes);
  const prop = (over: Record<string, unknown>, b = p('a')) => ({ ...b, props: { ...b.props, ...over } });
  const styled = (styles: Record<string, unknown>) => ({ ...p('a'), content: [{ type: 'text', text: 'a', styles }] });

  it('nennt Farbe, Ausrichtung und Art in Worten', async () => {
    expect(await notes(prop({ textColor: 'red' }), prop({ textColor: 'blue' }))).toEqual([['Textfarbe: Blau'], ['Textfarbe: Rot']]);
    expect(await notes(prop({ textAlignment: 'right' }), prop({ textAlignment: 'center' }))).toEqual([['Ausrichtung: Zentriert'], ['Ausrichtung: Rechts']]);
    expect(await notes({ ...p('a'), type: 'quote' }, { ...p('a'), type: 'bulletListItem' })).toEqual([['Art: Aufzählung'], ['Art: Zitat']]);
  });

  it('nennt Haken, Fälligkeit, Formatierung und Linkziel', async () => {
    const [v] = await (async () => {
      const id = await note(api, [task('a')]);
      await clash(api, id, { a: task('a', 'dort') }, { a: task('a', 'hier') });
      return api.syncConflicts(id);
    })();
    // Haken und Text derselben Aufgabe zugleich strittig.
    v.sides[1].block!.props = { ...v.sides[1].block!.props, checked: true };
    expect(sideViews(v).map((s) => s.notes)).toEqual([['Haken: nicht gesetzt'], ['Haken: gesetzt']]);
    const due = (at: string) => ({ ...p('a'), content: [{ type: 'due', props: { at: Date.parse(at), allDay: true, tz: 'Europe/Berlin' } }] });
    expect((await notes(due('2027-03-04T12:00'), due('2027-03-05T12:00'))).map((n) => n[0])).toEqual([expect.stringMatching(/^Fälligkeit: Freitag, 5\. März 2027/), expect.stringMatching(/^Fälligkeit: Donnerstag, 4\. März 2027/)]);
    expect(await notes(styled({ bold: true }), styled({ italic: true }))).toEqual([['Kursiv: „a“', 'Fett: ohne'], ['Kursiv: ohne', 'Fett: „a“']]);
    const link = (href: string) => ({ ...p('a'), content: [{ type: 'link', href, content: [{ type: 'text', text: 'a', styles: {} }] }] });
    expect(await notes(link('https://x.de'), link('https://y.de'))).toEqual([['Link: „a“ → https://y.de'], ['Link: „a“ → https://x.de']]);
  });

  it('Datei: Name, sonst dass es eine andere ist; Tabelle ohne Text', async () => {
    const file = (url: string, name: string, type = 'file'): BlockJson => ({ id: 'a', type, props: { url, name, caption: '' }, children: [] }) as unknown as BlockJson;
    expect((await view(file('attachment:1', 'a.pdf'), file('attachment:2', 'b.pdf'), file('attachment:0', 'c.pdf'))).map((s) => [s.text, s.notes])).toEqual([['b.pdf', []], ['a.pdf', []]]);
    expect(await notes(file('attachment:1', 'a.pdf'), file('attachment:2', 'a.pdf'), file('attachment:0', 'c.pdf'))).toEqual([[], ['Eine andere Datei mit demselben Namen.']]);
    expect((await view(file('attachment:1', 'a.png', 'image'), file('attachment:2', 'a.png', 'image'), file('attachment:0', 'c.png', 'image'))).map((s) => s.image)).toEqual(['attachment:2', 'attachment:1']);
    const table = (rows: number): BlockJson => ({ id: 'a', type: 'table', props: { textColor: 'default' }, content: { type: 'tableContent', rows: Array.from({ length: rows }, () => ({ cells: [[], []] })) }, children: [] }) as unknown as BlockJson;
    expect((await view(table(1), table(2), table(3))).map((s) => [s.text, s.notes])).toEqual([['', ['Größe: 2 Zeilen, 2 Spalten']], ['', ['Größe: 1 Zeile, 2 Spalten']]]);
    // Ein Absatz hat weder Größe noch Kopfzeile: Seine Fassung nennt sie auch nicht als fehlend.
    const [one, other] = await notes(table(1), p('a', 'b'), p('a', 'c'));
    expect([one, other].flat().filter((n) => n.includes('ohne'))).toEqual([]);
    expect([one, other].flat()).toEqual(expect.arrayContaining(['Art: Tabelle', 'Größe: 1 Zeile, 2 Spalten']));
  });

  it('nur Leerzeichen, und was sich gar nicht zeigen lässt: nie zwei gleiche Fassungen', async () => {
    expect(await notes(p('a', 'a  b'), p('a', 'a b'))).toEqual([[], ['Im Text sind nur Leerzeichen oder Zeilenumbrüche anders.']]);
    const { textColor: _, ...rest } = p('a').props as Record<string, unknown>;
    expect(await notes({ ...p('a'), props: rest }, p('a'), prop({ textColor: 'red' }))).toEqual([[], [expect.stringMatching(/^Sieht aus wie Fassung 1\./)]]);
  });
});

describe('Kein Aufwand ohne Konflikt', () => {
  const typeOften = async (e: ReturnType<typeof editorIn>) => {
    e.cursor('a');
    for (let i = 0; i < 4; i++) {
      e.type('x');
      await pass(3000);
    }
    e.key('Enter');
    await pass(3000);
    e.act((bn) => bn.removeBlocks(['b']));
    await pass(3000);
  };

  it('weder Tippen noch Speichern fragt nach, nichts erscheint', async () => {
    const id = await note(api, [p('a'), p('b'), p('c')]);
    const asked = vi.spyOn(api, 'syncConflicts');
    const e = (await openNote(api, id)).editor();
    await typeOften(e);
    expect(asked).toHaveBeenCalledTimes(1); // beim Öffnen
    expect([document.querySelector('[class*="wl-conflict"]'), marked()]).toEqual([null, []]);
  });

  it('auch nicht im eigenen Fenster, das seine Speicherungen selbst hört', async () => {
    await import('../editor/Editor');
    const id = await note(api, [p('a'), p('b'), p('c')]);
    const asked = vi.spyOn(api, 'syncConflicts');
    render(<DocWindow api={api} id={id} onClose={() => {}} />);
    await pass(100);
    const before = asked.mock.calls.length;
    await typeOften(editorIn());
    expect([before, asked.mock.calls.length]).toEqual([1, 1]);
  });

  it('ohne Abgleich bleibt alles weg', async () => {
    const id = await note(api, [p('a')]);
    await clash(api, id, { a: p('a', 'dort') }, { a: p('a', 'hier') });
    api.putSync(syncStatus({ available: false }));
    await openNote(api, id);
    expect([line(), marked()]).toEqual(['', []]);
  });
});

describe('Papierkorb und Historie', () => {
  it('dort ist nichts zu wählen; zurückgeholt steht es wieder da', async () => {
    const id = await note(api, [p('a')], 'Alt');
    await clash(api, id, { a: p('a', 'dort') }, { a: p('a', 'hier') });
    await titleClash(api, id, 'T1', 'T2');
    await api.trash(id);
    await openNote(api, id);
    expect([line(), marked(), document.querySelector('.wl-conflict-pick')]).toEqual(['', [], null]);
    await click('Wiederherstellen');
    expect([line(), marked()]).toEqual(['2 Stellen auf zwei Geräten geändertAnsehen', ['a']]);
    await click('Historie');
    expect([line(), document.querySelector('.wl-conflict-pick')]).toEqual(['', null]);
    cleanup();
    const person = await personClash(api, { company: 'Dort' }, { company: 'Hier' });
    await api.trashPerson(person);
    await openPerson(api, person);
    expect([line(), document.querySelector('.wl-conflict-pick')]).toEqual(['', null]);
    await click('Wiederherstellen');
    expect(line()).toBe('1 Stelle auf zwei Geräten geändertAnsehen');
  });
});

describe('App', () => {
  const open = async (over = {}) => {
    await import('../editor/Editor');
    api.putSync(syncStatus(over));
    render(<App api={api} />);
    await pass(100);
  };
  const go = async (view: string) => {
    fireEvent.click(screen.getByRole('button', { name: 'Weitere Aktionen' }));
    fireEvent.click(screen.getByRole('menuitem', { name: view }));
    await pass(100);
  };
  const list = () => screen.queryByRole('region', { name: 'Zu entscheiden' });
  const palette = async () => {
    fireEvent.keyDown(window, { key: 'k', ctrlKey: true });
    await pass(100);
    fireEvent.change(screen.getByRole('combobox'), { target: { value: 'Geändertes' } });
    await pass(500);
    return screen.queryByRole('option', { name: /Auf zwei Geräten Geändertes ansehen/ });
  };

  it('„Zu entscheiden“ öffnet Notiz und Person an ihrer Stelle; der Dialog sperrt die App', async () => {
    const id = await note(api, [p('a'), p('b')], '');
    await clash(api, id, { b: p('b', 'dort') }, { b: p('b', 'hier und jetzt') });
    const person = await personClash(api, { phones: [{ label: '', value: '1' }], company: 'Dort' }, { phones: [{ label: '', value: '2' }], company: 'Hier' });
    await open();
    await go('Sync');
    expect(within(list()!).getAllByRole('heading', { level: 3 }).map((h) => h.textContent)).toEqual(['Ohne Titel', 'Anna Berger']);
    expect(within(list()!).getAllByRole('button').map((b) => b.textContent)).toEqual(['Absatz: hier und jetzt', 'Firma: Hier', 'Telefon: 2']);
    expect(within(within(list()!).getByRole('list', { name: 'Anna Berger' })).getAllByRole('button')).toHaveLength(2);
    await click(/Telefon/);
    expect(screen.getByRole('button', { name: 'Telefon: Fassung wählen' })).toHaveFocus();
    await click('Telefon: Fassung wählen');
    const page = document.querySelector('.wl-app')!;
    expect(page).toHaveAttribute('inert');
    expect(dialog()!.closest('[inert]')).toBeNull();
    fireEvent.keyDown(window, { key: 'n', ctrlKey: true });
    fireEvent.keyDown(document.activeElement!, { key: 'Escape' });
    await pass(100);
    expect([dialog(), page.hasAttribute('inert')]).toEqual([null, false]);
    expect((await api.getPerson(person)).id).toBe(person);
    await go('Sync');
    await click(/Absatz/);
    await pass(500);
    expect(editorIn().where().id).toBe('b');
    await click(/^Ansehen/);
    await take(1);
    await go('Sync');
    expect(within(list()!).getAllByRole('button')).toHaveLength(2);
  });

  it('der Befehl steht nur da, wenn es etwas gibt; der Papierkorb zählt nicht', async () => {
    const id = await note(api, [p('a')], 'Einkauf');
    await open();
    expect(await palette()).toBeNull();
    fireEvent.keyDown(screen.getByRole('combobox'), { key: 'Escape' });
    await act(() => clash(api, id, { a: p('a', 'dort') }, { a: p('a', 'hier') }));
    await act(async () => api.emit('sync-changed'));
    await pass(100);
    const command = await palette();
    expect(command).not.toBeNull();
    fireEvent.click(command!);
    await pass(100);
    expect(list()).toHaveTextContent('Einkauf');
    await act(async () => void (await api.trash(id)));
    await pass(100);
    expect(list()).toBeNull();
    await act(async () => void (await api.restore(id)));
    await pass(100);
    expect(list()).toHaveTextContent('Einkauf');
  });

  it('lässt sich die Liste nicht laden, steht das da', async () => {
    const id = await note(api, [p('a')], 'Einkauf');
    await clash(api, id, { a: p('a', 'dort') }, { a: p('a', 'hier') });
    await open();
    vi.spyOn(api, 'syncConflicts').mockRejectedValueOnce(new Error('kaputt'));
    await go('Sync');
    expect(within(list()!).getByRole('alert')).toHaveTextContent('Die Fassungen konnten nicht geladen werden: kaputt');
    await click('Erneut versuchen');
    expect(list()).toHaveTextContent('Einkauf');
  });

  it('beim Tippen erledigt: Auch die Zahl in der Kopfzeile geht mit', async () => {
    const id = await note(api, [p('a'), p('b')], 'Einkauf');
    await clash(api, id, { a: p('a', 'dort') }, { a: p('a', 'hier') });
    await open();
    await go('Sync');
    await click(/Absatz: hier/);
    const badge = document.querySelector('.wl-syncbadge')!;
    const before = badge.outerHTML;
    editorIn().act((bn) => bn.removeBlocks(['a']));
    await pass(3000);
    expect(document.querySelector('.wl-syncbadge')?.outerHTML).not.toBe(before);
  });
});
