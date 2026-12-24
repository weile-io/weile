// Die Notizansicht mit dem echten Editor, wenn ein anderes Gerät (oder die Aufgabenliste) die offene Notiz ändert.
import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createMemoryApi } from '../api/memory';
import type { WeileApi } from '../api/types';
import { DocWindow } from '../DocWindow';
import { anythingOpen, canRetry, clearLost, keepLost, markFailed, markSaved, openTexts, saveState, unsavedTexts } from '../lib/pendingSaves';
import { editorIn, foreign, note, openNote, p, pass, setText, stubLayout, task, textOf, type MemoryApi } from '../test/editor';

let api: MemoryApi;
beforeEach(() => {
  vi.useFakeTimers();
  stubLayout();
  api = createMemoryApi();
});
afterEach(async () => {
  cleanup();
  await pass(5000); // auch, was ein gescheiterter Test noch laufen ließ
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

/** Hält das Laden für den Editor an, mit dem Stand von jetzt. */
function holdLoads() {
  const get = api.getDocument;
  const loads: (() => void)[] = [];
  api.getDocument = async (...args) => {
    const d = await get(...args);
    if (args[1]?.forEditor) await new Promise<void>((go) => loads.push(go));
    return d;
  };
  return () => {
    api.getDocument = get;
    return act(async () => loads.splice(0).forEach((go) => go()));
  };
}
const slowSaves = (ms: number) => {
  const save = api.saveDocument;
  api.saveDocument = async (...args) => {
    await new Promise((go) => setTimeout(go, ms));
    return save(...args);
  };
};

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

describe('Laden nach einem Ereignis scheitert', () => {
  it('Titel von dort: nachgeholt bei der nächsten Speicherung', async () => {
    const id = await note(api, [p('a')], 'Alt');
    const view = await openNote(api, id);
    const get = api.getDocument;
    api.getDocument = async (...args) => {
      if (args[1]?.forEditor) throw new Error('gesperrt');
      return get(...args);
    };
    await foreignTitle(id, 'Von dort');
    await pass(3000);
    api.getDocument = get;
    expect(title()).toHaveValue('Alt');
    view.editor().cursor('a');
    view.editor().type('1');
    await pass(3000);
    expect(title()).toHaveValue('Von dort');
  });

  it.each(['Speicherung', 'Fokus'])('nachgeholt bei: %s', async (when) => {
    const id = await note(api, [p('a'), p('b')]);
    const view = await openNote(api, id);
    const get = api.getDocument;
    api.getDocument = async (...args) => {
      if (args[1]?.forEditor) throw new Error('gesperrt');
      return get(...args);
    };
    await foreign(api, id, (bs) => setText(bs, 'a', 'dort'));
    await pass(3000);
    api.getDocument = get;
    expect(view.editor().text('a')).toBe('a');
    if (when === 'Fokus') act(() => void window.dispatchEvent(new Event('focus')));
    else {
      view.editor().cursor('b');
      view.editor().type('1');
    }
    await pass(3000);
    expect(view.editor().text('a')).toBe('dort');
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

  /** Tippt „Hier“, bis es gespeichert ist; der Cursor steht nach dem dritten Zeichen. */
  const typeHere = async () => {
    act(() => title().focus());
    fireEvent.change(title(), { target: { value: 'Hier' } });
    title().setSelectionRange(3, 3);
    await pass(600);
  };

  it('der Cursor steht darin: erst nach der Tipp-Pause, und er bleibt an seiner Stelle', async () => {
    const id = await note(api, [p('a')], 'Alt');
    await openNote(api, id);
    await typeHere();
    await foreignTitle(id, 'Hier und dort');
    await pass(100);
    expect([title().value, hint()]).toEqual(['Hier', '']);
    await pass(500);
    expect([title().value, title().selectionStart]).toEqual(['Hier und dort', 3]);
    expect(hint()).not.toBe('');
    await foreignTitle(id, 'Von: Hier und dort');
    await pass(100);
    expect([title().value, title().selectionStart]).toEqual(['Von: Hier und dort', 8]);
  });

  it('vor Ablauf der Pause weitergetippt: Das Getippte bleibt, der andere ist wählbar', async () => {
    const id = await note(api, [p('a')], 'Alt');
    await openNote(api, id);
    await typeHere();
    await foreignTitle(id, 'Von dort');
    await pass(100);
    fireEvent.change(title(), { target: { value: 'Hier!' } });
    await pass(3000);
    expect(title()).toHaveValue('Hier!');
    expect((await api.getDocument(id)).title).toBe('Hier!');
    expect(api.testing.conflicts).toEqual([expect.objectContaining({ field: 'title', value: 'Von dort' })]);
  });

  it('verlässt der Cursor das Feld, erscheint er gleich; während eine Eingabemethode läuft, nicht', async () => {
    const id = await note(api, [p('a')], 'Alt');
    await openNote(api, id);
    await typeHere();
    fireEvent.compositionStart(title());
    await foreignTitle(id, 'Von dort');
    await pass(5000);
    expect(title()).toHaveValue('Hier');
    fireEvent.compositionEnd(title());
    act(() => title().blur());
    await pass(50);
    expect(title()).toHaveValue('Von dort');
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

  it('getippt, während der Stand von dort lädt: Der getippte bleibt', async () => {
    const id = await note(api, [p('a')], 'Alt');
    await openNote(api, id);
    const release = holdLoads();
    await foreignTitle(id, 'Von dort');
    await pass(10);
    fireEvent.change(title(), { target: { value: 'Hier' } });
    await release();
    await pass(10);
    expect(title()).toHaveValue('Hier');
    await pass(2000);
    expect((await api.getDocument(id)).title).toBe('Hier');
    expect(api.testing.conflicts).toEqual([expect.objectContaining({ field: 'title', value: 'Von dort' })]);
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

  it('drüben hineingelegt, das Speichern hier scheitert: bleibt bearbeitbar, die nächste Eingabe holt sie zurück', async () => {
    const id = await note(api, [p('a')]);
    const view = await openNote(api, id);
    view.editor().cursor('a');
    view.editor().type(' hier');
    api.testing.failNextSave();
    await trashThere(id);
    await pass(100);
    expect(screen.queryByText(/liegt im Papierkorb/)).toBeNull();
    expect(view.editor().text('a')).toBe('a hier');
    view.editor().type('!');
    await pass(3000);
    const now = await api.getDocument(id);
    expect([now.deletedAt, textOf(now.blocks[0])]).toEqual([null, 'a hier!']);
  });

  it('drüben hineingelegt, während hier der Titel getippt wird: bleibt bearbeitbar und kommt zurück', async () => {
    const id = await note(api, [p('a')], 'Alt');
    await openNote(api, id);
    const release = holdLoads();
    await trashThere(id);
    await pass(10);
    fireEvent.change(title(), { target: { value: 'Neu' } });
    await release();
    await pass(10);
    expect(title().readOnly).toBe(false);
    await pass(2000);
    const now = await api.getDocument(id);
    expect([now.deletedAt, now.title]).toEqual([null, 'Neu']);
  });

  it('Titel getippt und zurückgenommen, drüben im Papierkorb: Die nächste Eingabe im Text wird nicht abgelehnt', async () => {
    const id = await note(api, [p('a')], 'Alt');
    const view = await openNote(api, id);
    await api.trash(id); // das Ereignis steht noch aus
    fireEvent.change(title(), { target: { value: 'Alt!' } });
    fireEvent.change(title(), { target: { value: 'Alt' } });
    await pass(1000);
    view.editor().cursor('a');
    view.editor().type(' hier');
    await pass(3000);
    expect(view.errors).toEqual([]);
    const now = await api.getDocument(id);
    expect([now.deletedAt, textOf(now.blocks[0])]).toEqual([null, 'a hier']);
  });

  it('hier hineingelegt, gleich nach dem Titel: Der Titel ist gespeichert, und sie bleibt darin', async () => {
    const id = await note(api, [p('a')], 'Alt');
    const set = api.setTitle;
    api.setTitle = async (...args) => {
      await new Promise((go) => setTimeout(go, 300));
      return set(...args);
    };
    const onTrashed = vi.fn();
    await openNote(api, id, { onTrashed });
    fireEvent.change(title(), { target: { value: 'Neu' } });
    await click('Weitere Aktionen für dieses Dokument');
    await act(async () => fireEvent.click(screen.getByRole('menuitem', { name: 'In den Papierkorb' })));
    await pass(10);
    expect(onTrashed).not.toHaveBeenCalled();
    await pass(2000);
    expect(onTrashed).toHaveBeenCalledTimes(1);
    const now = await api.getDocument(id);
    expect([now.deletedAt !== null, now.title]).toEqual([true, 'Neu']);
  });

  it.each(['Text', 'Titel'])('lässt sich die letzte Eingabe nicht speichern (%s), bleibt sie hier: Sonst holte die Eingabe sie zurück', async (where) => {
    const id = await note(api, [p('a')], 'Alt');
    const onTrashed = vi.fn();
    const view = await openNote(api, id, { onTrashed });
    if (where === 'Titel') {
      vi.spyOn(api, 'setTitle').mockRejectedValue(new Error('voll'));
      fireEvent.change(title(), { target: { value: 'Neu' } });
    } else {
      vi.spyOn(api, 'saveDocument').mockRejectedValue(new Error('voll'));
      view.editor().cursor('a');
      view.editor().type(' hier');
    }
    await click('Weitere Aktionen für dieses Dokument');
    await act(async () => fireEvent.click(screen.getByRole('menuitem', { name: 'In den Papierkorb' })));
    await pass(100);
    expect(onTrashed).not.toHaveBeenCalled();
    expect((await api.getDocument(id)).deletedAt).toBeNull();
    expect(view.errors.at(-1)).toBe('Nicht in den Papierkorb gelegt: Deine letzte Eingabe ließ sich nicht speichern.');
    expect(unsavedTexts()).toHaveLength(1);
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
    const writeText = vi.fn(async () => {});
    vi.stubGlobal('navigator', Object.assign(Object.create(navigator), { clipboard: { writeText } }));
    await click('Text kopieren');
    expect(writeText).toHaveBeenCalledWith('Notiz\n\na wichtig');
    expect(screen.getByText('Kopiert.')).toBeInTheDocument();
  });
});

describe('Endgültig gelöscht', () => {
  const purgeThere = (id: string) =>
    act(async () => {
      await api.trash(id);
      await api.purge(id);
      api.emit('documents-changed');
    });

  it('ohne Ungespeichertes: nur der Hinweis', async () => {
    const id = await note(api, [p('a')]);
    const view = await openNote(api, id);
    await purgeThere(id);
    await pass(100);
    expect(screen.getByText(/endgültig gelöscht/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Text kopieren' })).toBeNull();
    expect([unsavedTexts(), view.errors, saveState()]).toEqual([[], [], 'saved']);
  });

  it.each(['Text', 'Titel'])('weitergetippt, bevor das Ereignis kommt (%s): der Hinweis statt einer rohen Fehlermeldung', async (where) => {
    const id = await note(api, [p('a')], 'Alt');
    const view = await openNote(api, id);
    await api.trash(id);
    await api.purge(id);
    if (where === 'Titel') fireEvent.change(title(), { target: { value: 'Neu' } });
    else {
      view.editor().cursor('a');
      view.editor().type(' hier');
    }
    await pass(2000);
    expect(screen.getByText(/endgültig gelöscht/)).toBeInTheDocument();
    expect(view.errors).toEqual([]);
    expect(unsavedTexts()).toEqual([where === 'Titel' ? { title: 'Neu', text: '' } : { title: 'Alt', text: 'a hier' }]);
    expect(screen.getByRole('button', { name: 'Text kopieren' })).toBeInTheDocument();
  });

  it.each(['Text', 'Titel'])('sie ist beim Speichern schon verlassen (%s): Die Meldung sagt es in Worten', async (where) => {
    const id = await note(api, [p('a')], 'Alt');
    const view = await openNote(api, id);
    await api.trash(id);
    await api.purge(id);
    if (where === 'Titel') fireEvent.change(title(), { target: { value: 'Neu' } });
    else {
      view.editor().cursor('a');
      view.editor().type(' hier');
    }
    view.unmount();
    await pass(2000);
    expect(view.errors).toEqual([
      `„${where === 'Titel' ? 'Neu' : 'Alt'}“ wurde inzwischen endgültig gelöscht. Deine letzte Eingabe ließ sich nicht speichern. Weile hat sie noch, aber nur bis zum Beenden.`,
    ]);
    expect(unsavedTexts()).toHaveLength(1);
  });

  it('im Notizfenster: kein „Im Hauptfenster öffnen“ und kein roher Fehler, auch nicht beim Öffnen', async () => {
    const id = await note(api, [p('a')], 'Alt');
    const win = render(<DocWindow api={api} id={id} onClose={() => {}} />);
    await pass(300);
    expect(screen.getByRole('button', { name: 'Im Hauptfenster öffnen' })).toBeInTheDocument();
    await purgeThere(id);
    await pass(100);
    expect(screen.queryByRole('button', { name: 'Im Hauptfenster öffnen' })).toBeNull();
    win.unmount();
    render(<DocWindow api={api} id={id} onClose={() => {}} />);
    await pass(300);
    expect(screen.getByText(/endgültig gelöscht/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Im Hauptfenster öffnen' })).toBeNull();
    expect(document.querySelector('.wl-error')).toBeNull();
  });

  it.each([
    ['Text', { title: 'Alt', text: 'a hier' }],
    ['Titel', { title: 'Neu', text: '' }],
    ['beides', { title: 'Neu', text: 'a hier' }],
  ])('steht nur noch zum Kopieren da und ist damit erledigt (%s)', async (what, kept) => {
    const id = await note(api, [p('a')], 'Alt');
    const view = await openNote(api, id);
    await api.trash(id);
    await api.purge(id);
    if (what !== 'Titel') {
      view.editor().cursor('a');
      view.editor().type(' hier');
    }
    if (what !== 'Text') fireEvent.change(title(), { target: { value: 'Neu' } });
    await pass(2000);
    expect(openTexts()).toEqual([kept]);
    expect([canRetry(), anythingOpen()]).toEqual([false, true]);
    Object.assign(navigator, { clipboard: { writeText: vi.fn(async () => {}) } });
    await click('Text kopieren');
    expect(screen.getByText('Kopiert.')).toBeInTheDocument();
    expect([openTexts(), anythingOpen()]).toEqual([[], false]);
    await click('Text kopieren'); // noch einmal geht, mit demselben Text
    expect(vi.mocked(navigator.clipboard.writeText).mock.calls.map(([x]) => x)).toEqual(Array(2).fill([kept.title, kept.text].filter(Boolean).join('\n\n')));
    view.unmount();
    await pass(2000);
    expect(anythingOpen()).toBe(false);
  });

  it('nur der Titel war noch offen: auch er lässt sich kopieren', async () => {
    const id = await note(api, [p('a')], 'Alt');
    await openNote(api, id);
    fireEvent.change(title(), { target: { value: 'Neu' } });
    await purgeThere(id);
    await pass(2000);
    expect(unsavedTexts()).toEqual([{ title: 'Neu', text: '' }]);
    expect(screen.getByRole('button', { name: 'Text kopieren' })).toBeInTheDocument();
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

  it('Haken in der Liste und Text von dort, während ein früherer Stand zu sehen ist: Hier zurückgenommen gilt', async () => {
    const { id, editor } = await inThePast();
    await act(async () => void (await api.setTaskChecked(id, 'a', true)));
    await foreign(api, id, (bs) => setText(bs, 'a', 'dort'));
    await click('Historie');
    expect(editor().blocks()[0]).toMatchObject({ props: { checked: true }, content: [{ text: 'dort' }] });
    editor().act((bn) => bn.updateBlock('a', { props: { checked: false } }));
    await pass(3000);
    expect((await stored(id))[0].props!.checked).toBe(false);
    expect(await stored(id)).toEqual(editor().blocks());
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

  it('dasselbe bei langsamen Speicherungen', async () => {
    const id = await note(api, [p('a')]);
    await pass(1000);
    await foreign(api, id, (bs) => setText(bs, 'a', 'neuer'));
    const view = await openNote(api, id);
    await click('Historie');
    slowSaves(1500);
    fireEvent.change(screen.getByRole('slider'), { target: { value: '0' } });
    view.editor().cursor('a');
    view.editor().type(' mehr');
    await pass(100);
    await click('Historie');
    await pass(5000);
    expect(view.editor().text('a')).toBe('neuer mehr');
    view.editor().cursor('a');
    view.editor().type('!');
    await pass(5000);
    expect(textOf((await stored(id))[0])).toBe('neuer mehr!');
    expect(api.testing.conflicts).toEqual([]);
  });

  it('frühere Fassung eines Blocks wiederhergestellt, dabei woanders weitergetippt: beides da', async () => {
    const id = await note(api, [p('a'), p('b')]);
    await foreign(api, id, (bs) => setText(bs, 'a', 'neuer'));
    const view = await openNote(api, id);
    view.editor().cursor('a');
    view.editor().key('H', { ctrlKey: true, shiftKey: true });
    await pass(200);
    slowSaves(1500);
    const release = holdLoads();
    await act(async () => fireEvent.click(screen.getAllByRole('button', { name: 'Diese Fassung wiederherstellen' }).at(-1)!));
    await pass(10);
    view.editor().cursor('b');
    view.editor().type(' hier');
    await release();
    await pass(10);
    expect(view.editor().text('a')).toBe('a');
    await pass(5000);
    expect([view.editor().text('a'), view.editor().text('b')]).toEqual(['a', 'b hier']);
    view.editor().cursor('b');
    view.editor().type('!');
    await pass(5000);
    expect((await stored(id)).map(textOf)).toEqual(['a', 'b hier!']);
    expect(api.testing.conflicts).toEqual([]);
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

  it('Beenden: Auch das Notizfenster speichert sofort', async () => {
    const id = await note(api, [p('a')]);
    await import('../editor/Editor');
    render(<DocWindow {...doc(id)} onClose={() => {}} />);
    await pass(50);
    const page = editorIn(document.querySelector('.wl-docwindow')!);
    page.cursor('a');
    page.type(' hier');
    act(() => api.emit('quit-requested'));
    await pass(1);
    expect(textOf((await stored(id))[0])).toBe('a hier');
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

describe('Verlassen und gleich wiederkommen', () => {
  it('langsame Speicherungen: Gezeigt wird erst, was sie geschrieben haben', async () => {
    const id = await note(api, [p('a')]);
    const save = api.saveDocument;
    api.saveDocument = async (...args) => {
      await new Promise((go) => setTimeout(go, 1500));
      return save(...args);
    };
    const first = await openNote(api, id);
    first.editor().cursor('a');
    first.editor().type(' eins');
    await pass(900);
    first.editor().type(' zwei'); // wartet hinter der laufenden
    first.unmount();
    const second = await openNote(api, id);
    await pass(5000);
    expect(second.editor().text('a')).toBe('a eins zwei');
    second.editor().cursor('a');
    second.editor().type(' drei');
    await pass(5000);
    expect(textOf((await stored(id))[0])).toBe('a eins zwei drei');
    expect(api.testing.conflicts).toEqual([]);
  });

  it('eine Speicherung einer anderen Notiz, die nie antwortet, hält das Öffnen, Übernehmen und Schließen nicht auf', async () => {
    const [other, id] = [await note(api, [p('x')]), await note(api, [p('a')])];
    const save = api.saveDocument;
    let answer = () => {};
    api.saveDocument = async (...args) => {
      if (args[0] === other) await new Promise<void>((go) => (answer = go));
      return save(...args);
    };
    const first = await openNote(api, other);
    first.editor().cursor('x');
    first.editor().type(' hier');
    first.unmount();
    await pass(100);
    const view = await openNote(api, id);
    expect(view.editor().text('a')).toBe('a');
    await foreign(api, id, (bs) => setText(bs, 'a', 'dort'));
    await pass(3000);
    expect(view.editor().text('a')).toBe('dort');
    await click('Historie');
    await click('Historie');
    expect(view.editor().text('a')).toBe('dort');
    view.unmount();
    await pass(100);
    expect(api.openDocuments.get(id)).toBeUndefined();
    answer();
  });

  it('lief beim Öffnen noch die Speicherung einer anderen Notiz, lädt der Rand danach einmal neu', async () => {
    const [other, id] = [await note(api, [p('x')], 'Andere'), await note(api, [p('a')], 'Ziel')];
    const [save, context] = [api.saveDocument, vi.spyOn(api, 'backlinks')];
    const go: (() => void)[] = [];
    api.saveDocument = async (...args) => {
      await new Promise<void>((r) => go.push(r));
      return save(...args);
    };
    const first = await openNote(api, other);
    await act(async () => first.editor().bn.insertBlocks([{ type: 'paragraph', content: [{ type: 'docLink', props: { documentId: id } }] }], 'x', 'after'));
    first.unmount();
    await openNote(api, id, { hideSidebar: false });
    const mentions = () => screen.getByText('Backlinks').parentElement!.textContent;
    await pass(3000);
    expect(mentions()).toContain('Noch keine Backlinks.');
    const before = context.mock.calls.length;
    await act(async () => go.splice(0).forEach((r) => r()));
    await pass(3000);
    expect(mentions()).toContain('Steht schon weiter oben.'); // dieselbe Notiz unter „Zeitlich nah“
    expect(context.mock.calls.length).toBe(before + 1);
  });

  it('gescheiterte Speicherung hält das Laden nicht auf', async () => {
    const id = await note(api, [p('a')]);
    const first = await openNote(api, id);
    first.editor().cursor('a');
    first.editor().type(' weg');
    api.testing.failNextSave();
    first.unmount();
    const second = await openNote(api, id);
    expect(second.editor().text('a')).toBe('a');
    expect(unsavedTexts()).toEqual([{ title: '', text: 'a weg' }]);
  });
});

describe('Beenden', () => {
  const cover = () => document.querySelector('.wl-quitting');
  const quit = () => act(async () => api.emit('quit-requested'));
  /** Speicherungen antworten erst auf Zuruf. */
  const heldSaves = () => {
    const save = api.saveDocument;
    const go: (() => void)[] = [];
    api.saveDocument = async (...args) => {
      await new Promise<void>((r) => go.push(r));
      return save(...args);
    };
    return go;
  };
  const next = async (go: (() => void)[]) => {
    await act(async () => go.shift()!());
    await pass(200);
  };
  const shown = async (id: string) => {
    await import('../editor/Editor');
    render(<DocWindow api={api} id={id} onClose={() => {}} />);
    await pass(300);
    return editorIn();
  };

  it('von da an nimmt das Fenster keine Eingabe mehr an und sagt, warum', async () => {
    const id = await note(api, [p('a')]);
    const e = await shown(id);
    const go = heldSaves();
    e.cursor('a');
    act(() => e.dom.focus());
    e.type(' eins');
    expect(cover()).toBeNull();
    await quit();
    await pass(500);
    expect(cover()).toHaveTextContent('Weile wird beendet …');
    expect(cover()!.closest('[inert]')).toBeNull();
    expect(document.querySelector('.wl-app')).toHaveAttribute('inert');
    expect(e.dom).not.toHaveFocus();
    for (const type of ['keydown', 'beforeinput', 'paste', 'drop']) {
      const event = new Event(type, { bubbles: true, cancelable: true });
      const seen = vi.fn();
      e.dom.addEventListener(type, seen);
      e.dom.dispatchEvent(event);
      expect([type, event.defaultPrevented, seen.mock.calls.length]).toEqual([type, true, 0]);
    }
    expect(api.calls).toEqual([]);
    await next(go);
    expect(api.calls).toEqual(['quitReady:saved']);
  });

  it('kommt während einer langsamen Speicherung noch Text dazu, wird auch er gespeichert, bevor das Fenster antwortet', async () => {
    const id = await note(api, [p('a')]);
    const e = await shown(id);
    const go = heldSaves();
    e.cursor('a');
    e.type(' eins');
    await quit();
    await pass(200);
    e.type(' zwei'); // etwa das Ende einer Eingabemethode
    await next(go);
    expect(api.calls).toEqual([]);
    await next(go);
    expect(api.calls).toEqual(['quitReady:saved']);
    expect(textOf((await stored(id))[0])).toBe('a eins zwei');
  });

  it('eine laufende Eingabemethode wird erst abgeschlossen', async () => {
    const id = await note(api, [p('a')]);
    const e = await shown(id);
    act(() => e.dom.focus());
    fireEvent.compositionStart(e.dom);
    // Der Browser schließt sie ab, wenn das Feld den Fokus verliert; der Text kommt kurz danach an.
    e.dom.addEventListener('blur', () => {
      const event = new Event('beforeinput', { bubbles: true, cancelable: true });
      e.dom.dispatchEvent(event);
      expect(event.defaultPrevented).toBe(false);
      fireEvent.compositionEnd(e.dom);
      setTimeout(() => {
        e.cursor('a');
        e.type(' 日本');
      }, 50);
    });
    let then = '';
    api.quitReady = async () => void (then = textOf((await stored(id))[0]));
    await quit();
    await pass(1000);
    expect(then).toBe('a 日本');
  });

  it('nur aufgehobener Text einer verlassenen Notiz, oder nur ein gescheitertes Speichern: beides heißt „nicht gespeichert“', async () => {
    const id = await note(api, [p('a')]);
    await shown(id);
    keepLost({ title: 'Andere', text: 'weg' }, 'andere');
    expect(saveState()).toBe('saved');
    await quit();
    await pass(200);
    expect(api.calls).toEqual(['quitReady:unsaved']);
    cleanup();
    clearLost();
    await shown(id);
    markFailed('doc:andere');
    expect(unsavedTexts()).toEqual([]);
    await quit();
    await pass(200);
    markSaved('doc:andere');
    expect(api.calls).toEqual(['quitReady:unsaved', 'quitReady:unsaved']);
  });

  it('kommt der Text nie an, heißt die Antwort „nicht gespeichert“', async () => {
    const id = await note(api, [p('a')]);
    const e = await shown(id);
    vi.spyOn(api, 'saveDocument').mockRejectedValue(new Error('voll'));
    e.cursor('a');
    e.type(' eins');
    await quit();
    await pass(1000);
    expect(api.calls).toEqual(['quitReady:unsaved']);
  });
});
