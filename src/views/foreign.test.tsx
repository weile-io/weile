// Die Notizansicht mit dem echten Editor, wenn ein anderes Gerät (oder die Aufgabenliste) die offene Notiz ändert.
import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createMemoryApi } from '../api/memory';
import type { WeileApi } from '../api/types';
import { DocWindow } from '../DocWindow';
import { clearLost, markSaved, saveState, unsavedTexts } from '../lib/pendingSaves';
import { editorIn, foreign, note, openNote, p, pass, setText, stubLayout, task, textOf, type MemoryApi } from '../test/editor';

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
  for (const key of ['doc', 'title']) for (let i = 1; i < 5; i++) markSaved(`${key}:doc-000${i}`);
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

const hint = (root: HTMLElement = document.body) => root.querySelector('.wl-doc__foreign')?.textContent ?? '';
const title = () => screen.getByLabelText<HTMLInputElement>('Titel');
const click = async (name: string) => {
  await act(async () => fireEvent.click(screen.getByRole('button', { name })));
  await pass(100);
};
const stored = async (id: string) => (await api.getDocument(id)).blocks;
/** Eine Änderung am Titel von dort: ohne Ausgangsstand, wie ein zweites Fenster. */
const foreignTitle = (id: string, text: string) =>
  act(async () => {
    await api.setTitle(id, text);
    api.emit('documents-changed');
  });
const doc = (id: string) => ({ api: api as WeileApi, id });

describe('Hinweis', () => {
  it('nur, wenn sich an dieser Notiz etwas Sichtbares geändert hat, und nur kurz', async () => {
    const [id, other] = [await note(api, [p('a')]), await note(api, [p('x')])];
    await openNote(api, id);
    await act(async () => api.emit('documents-changed'));
    await foreign(api, other, (bs) => setText(bs, 'x', 'dort'));
    await pass(1500);
    expect(hint()).toBe('');
    await foreign(api, id, (bs) => setText(bs, 'a', 'dort'));
    await pass(100);
    expect(hint()).toBe('Auf einem anderen Gerät geändert');
    expect(screen.queryByRole('button', { name: 'Neu laden' })).toBeNull();
    await pass(6000);
    expect(hint()).toBe('');
  });

  it('nicht für eine Änderung aus der Liste, auch nicht nach einem Ereignis ohne Folgen', async () => {
    const id = await note(api, [task('a'), p('b')]);
    const e = (await openNote(api, id)).editor();
    await act(async () => api.emit('documents-changed'));
    await pass(100);
    e.cursor('b');
    e.type('1');
    await act(async () => void (await api.setTaskChecked(id, 'a', true)));
    await pass(5000);
    expect(e.blocks()[0].props!.checked).toBe(true);
    expect(hint()).toBe('');
  });
});

describe('Titel', () => {
  it('nicht in Bearbeitung: übernommen', async () => {
    const id = await note(api, [p('a')], 'Alt');
    await openNote(api, id);
    await foreignTitle(id, 'Von dort');
    await pass(100);
    expect(title()).toHaveValue('Von dort');
    expect(hint()).not.toBe('');
  });

  it('hier in Bearbeitung: Der getippte bleibt, der andere ist wählbar', async () => {
    const id = await note(api, [p('a')], 'Alt');
    await openNote(api, id);
    fireEvent.change(title(), { target: { value: 'Hier' } });
    await foreignTitle(id, 'Von dort');
    await pass(2000);
    expect(title()).toHaveValue('Hier');
    expect((await api.getDocument(id)).title).toBe('Hier');
    expect(api.testing.conflicts).toEqual([expect.objectContaining({ field: 'title', value: 'Von dort' })]);
    expect(saveState()).toBe('saved');
  });

  it('weitergetippt, während der Titel gespeichert wird: nacheinander, nichts geht verloren', async () => {
    const id = await note(api, [p('a')], 'Alt');
    const set = api.setTitle;
    const go: (() => void)[] = [];
    api.setTitle = async (...args) => {
      await new Promise<void>((r) => go.push(r));
      return set(...args);
    };
    await openNote(api, id);
    fireEvent.change(title(), { target: { value: 'Eins' } });
    await pass(600);
    fireEvent.change(title(), { target: { value: 'Eins zwei' } });
    await pass(600);
    expect(go).toHaveLength(1);
    await act(async () => go.shift()!());
    await pass(10);
    expect(title()).toHaveValue('Eins zwei');
    await act(async () => go.shift()!());
    await pass(10);
    expect((await api.getDocument(id)).title).toBe('Eins zwei');
    expect(api.testing.conflicts).toEqual([]);
  });
});

describe('Papierkorb', () => {
  const trashThere = (id: string) =>
    act(async () => {
      await api.trash(id);
      api.emit('documents-changed');
    });

  it('drüben hineingelegt, hier nichts offen: schreibgeschützt, mit dem Stand von jetzt; drüben zurückgeholt: wieder bearbeitbar', async () => {
    const id = await note(api, [p('a')], 'Notiz');
    const view = await openNote(api, id);
    view.editor().cursor('a');
    view.editor().type(' hier');
    await pass(2000);
    await trashThere(id);
    await pass(100);
    expect(screen.getByText(/liegt im Papierkorb/)).toBeInTheDocument();
    expect(title().readOnly).toBe(true);
    expect(view.container.querySelector('.bn-editor')).toHaveAttribute('contenteditable', 'false');
    expect(view.editor().text('a')).toBe('a hier');
    await act(async () => {
      await api.restore(id);
      api.emit('documents-changed');
    });
    await pass(100);
    expect(screen.queryByText(/liegt im Papierkorb/)).toBeNull();
    view.editor().cursor('a');
    view.editor().type('!');
    await pass(2000);
    expect(textOf((await stored(id))[0])).toBe('a hier!');
  });

  it('drüben hineingelegt, während hier getippt wird: Die Eingabe holt sie zurück', async () => {
    const id = await note(api, [p('a')]);
    const view = await openNote(api, id);
    view.editor().cursor('a');
    view.editor().type(' hier');
    await trashThere(id);
    await pass(3000);
    expect(screen.queryByText(/liegt im Papierkorb/)).toBeNull();
    const now = await api.getDocument(id);
    expect([now.deletedAt, textOf(now.blocks[0])]).toEqual([null, 'a hier']);
    expect(view.errors).toEqual([]);
    view.editor().type(' und weiter');
    await pass(3000);
    expect(textOf((await stored(id))[0])).toBe('a hier und weiter');
  });

  it('hier zurückgeholt: Der Editor zeigt, was inzwischen dazukam', async () => {
    const id = await note(api, [task('a'), p('b')]);
    await api.trash(id);
    // Ohne Ereignis: Nur das neue Laden kann es zeigen.
    api.onDocumentsChanged = () => () => {};
    const view = await openNote(api, id);
    await act(async () => {
      const { blocks } = await api.getDocument(id);
      setText(blocks, 'b', 'dort');
      api.testing.foreignEdit(id, blocks);
    });
    await click('Wiederherstellen');
    expect(view.editor().text('b')).toBe('dort');
    view.editor().cursor('b');
    view.editor().type('!');
    await pass(3000);
    expect(await stored(id)).toEqual(view.editor().blocks());
    expect(api.testing.conflicts).toEqual([]);
  });

  it('endgültig gelöscht mit Ungespeichertem: Hinweis, und der Text ist aufgehoben', async () => {
    const id = await note(api, [p('a')], 'Notiz');
    const view = await openNote(api, id);
    view.editor().cursor('a');
    view.editor().type(' wichtig');
    await act(async () => {
      await api.trash(id);
      await api.purge(id);
      api.emit('documents-changed');
    });
    await pass(100);
    expect(screen.getByText(/endgültig gelöscht/)).toBeInTheDocument();
    expect(unsavedTexts()).toEqual([{ title: 'Notiz', text: 'a wichtig' }]);
  });
});

describe('Historie', () => {
  /** Zwei Stände, die Ansicht steht auf dem ersten. */
  async function inThePast(blocks = [task('a'), p('b')]) {
    const id = await note(api, blocks);
    await pass(1000);
    await foreign(api, id, (bs) => setText(bs, 'b', 'neuer'));
    const view = await openNote(api, id);
    await click('Historie');
    fireEvent.change(screen.getByRole('slider'), { target: { value: '0' } });
    await pass(200);
    expect(view.container.querySelector('.wl-editor--readonly')).not.toBeNull();
    return { id, ...view };
  }

  it('offen: nur gemerkt; beim Zurückkehren ist das Neue da', async () => {
    const { id, container, editor } = await inThePast();
    await foreign(api, id, (bs) => setText(bs, 'b', 'dort'));
    await pass(3000);
    expect(container.querySelector('.bn-editor')!.textContent).not.toContain('dort');
    await click('Historie');
    expect(editor().text('b')).toBe('dort');
    editor().cursor('b');
    editor().type('!');
    await pass(3000);
    expect(await stored(id)).toEqual(editor().blocks());
    expect(api.testing.conflicts).toEqual([]);
  });

  it('offen, aber der jetzige Stand ist zu sehen: gemerkt bis zum Schließen', async () => {
    const id = await note(api, [p('a')]);
    const view = await openNote(api, id);
    await click('Historie');
    await foreign(api, id, (bs) => setText(bs, 'a', 'dort'));
    await pass(3000);
    expect(view.editor().text('a')).toBe('a');
    await click('Historie');
    expect(view.editor().text('a')).toBe('dort');
    expect(hint()).not.toBe('');
  });

  it('Haken in der Liste, während ein früherer Stand zu sehen ist: danach da, und das Zurücknehmen von dort gilt', async () => {
    const { id, editor } = await inThePast();
    await act(async () => void (await api.setTaskChecked(id, 'a', true)));
    await click('Historie');
    expect(editor().blocks()[0].props!.checked).toBe(true);
    await foreign(api, id, (bs) => void (bs[0].props!.checked = false));
    await pass(100);
    editor().cursor('b');
    editor().type('!');
    await pass(3000);
    expect((await stored(id))[0].props!.checked).toBe(false);
    expect(await stored(id)).toEqual(editor().blocks());
    expect(api.testing.conflicts).toEqual([]);
  });

  it('kurz vor dem Wechsel in die Vergangenheit getippt: steht beim Zurückkehren da', async () => {
    const id = await note(api, [p('a')]);
    await pass(1000);
    await foreign(api, id, (bs) => setText(bs, 'a', 'neuer'));
    const view = await openNote(api, id);
    await click('Historie');
    view.editor().cursor('a');
    view.editor().type(' Satz');
    fireEvent.change(screen.getByRole('slider'), { target: { value: '0' } });
    view.editor().type(' mehr');
    await pass(200);
    fireEvent.change(screen.getByRole('slider'), { target: { value: screen.getByRole('slider').getAttribute('max')! } });
    await pass(200);
    expect(view.editor().text('a')).toBe('neuer Satz mehr');
    view.editor().cursor('a');
    view.editor().type('!');
    await pass(3000);
    expect(textOf((await stored(id))[0])).toBe('neuer Satz mehr!');
    expect(hint()).toBe('');
  });

  it('frühere Fassung wiederhergestellt: Von ihr geht die nächste Speicherung aus', async () => {
    const { id, editor } = await inThePast();
    await click('Diesen Stand wiederherstellen');
    expect(editor().text('b')).toBe('b');
    editor().cursor('b');
    editor().type('!');
    await pass(3000);
    expect(await stored(id)).toEqual(editor().blocks());
  });
});

describe('Mehrere Ansichten', () => {
  it('zwei nebeneinander: nur die betroffene, und die andere behält ihre Eingabe', async () => {
    const [one, two] = [await note(api, [p('a')]), await note(api, [p('b')])];
    const [left, right] = [await openNote(api, one), await openNote(api, two)];
    right.editor().cursor('b');
    right.editor().type(' hier');
    await foreign(api, one, (bs) => setText(bs, 'a', 'dort'));
    await pass(2000);
    expect([left.editor().text('a'), right.editor().text('b')]).toEqual(['dort', 'b hier']);
    expect([hint(left.container) !== '', hint(right.container)]).toEqual([true, '']);
    expect(textOf((await stored(two))[0])).toBe('b hier');
  });

  it('dieselbe Notiz in zwei Fenstern: Beide tippen, nichts geht verloren', async () => {
    const id = await note(api, [p('a'), p('b')]);
    render(<DocWindow {...doc(id)} onClose={() => {}} />);
    const view = await openNote(api, id);
    const window = editorIn(document.querySelector('.wl-docwindow')!);
    window.cursor('a');
    window.type(' Fenster');
    view.editor().cursor('b');
    view.editor().type(' Haupt');
    await pass(5000);
    expect((await stored(id)).map(textOf)).toEqual(['a Fenster', 'b Haupt']);
    expect(view.editor().blocks()).toEqual(await stored(id));
    view.editor().type('!');
    await pass(3000);
    window.cursor('a');
    window.type('!');
    await pass(3000);
    expect(window.blocks()).toEqual(await stored(id));
    expect((await stored(id)).map(textOf)).toEqual(['a Fenster!', 'b Haupt!']);
  });

  it('das Notizfenster erfährt von seinem eigenen Speichern: kein Hinweis, keine weitere Speicherung', async () => {
    const id = await note(api, [p('a')], 'Notiz');
    const save = vi.spyOn(api, 'saveDocument');
    await import('../editor/Editor');
    render(<DocWindow {...doc(id)} onClose={() => {}} />);
    await pass(50);
    const page = document.querySelector<HTMLElement>('.wl-docwindow')!;
    editorIn(page).cursor('a');
    editorIn(page).type(' hier');
    fireEvent.change(within(page).getByLabelText('Titel'), { target: { value: 'Neu' } });
    await pass(5000);
    expect(save).toHaveBeenCalledTimes(1);
    expect(hint()).toBe('');
    await foreign(api, id, (bs) => setText(bs, 'a', 'dort'));
    await pass(1500);
    expect(editorIn(page).text('a')).toBe('dort');
    expect(hint()).not.toBe('');
  });
});
