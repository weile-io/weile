// Löschfragen: auf einem Gerät endgültig gelöscht, auf einem anderen bearbeitet.
import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { App } from '../App';
import { DocWindow } from '../DocWindow';
import { createMemoryApi } from '../api/memory';
import type { PurgeQuestionView, SyncObject } from '../api/types';
import { setLang } from '../i18n';
import { clearLost, keepLost, saveState, unsavedTexts } from '../lib/pendingSaves';
import { questionText } from '../lib/questions';
import { clash } from '../test/conflicts';
import { editorIn, note, openNote, p, pass, stubLayout, type MemoryApi } from '../test/editor';
import { field, openPerson, type } from '../test/person';
import { noteWindowApi, syncError, syncStatus } from '../test/sync';
import { DocumentView } from '../views/DocumentView';

let api: MemoryApi;
beforeEach(() => {
  vi.useFakeTimers();
  stubLayout();
  api = createMemoryApi();
  api.putSync(syncStatus());
});
afterEach(async () => {
  cleanup();
  await pass(5000);
  clearLost();
  setLang('de');
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

const doc = (id: string): SyncObject => ({ kind: 'document', id });
const person = (id: string): SyncObject => ({ kind: 'person', id });
const newPerson = async (firstName = 'Anna', lastName = 'Berger') => {
  const { completePerson } = await import('../lib/people');
  return (await api.createPerson(completePerson({ firstName, lastName }))).id;
};
const purge = (o: SyncObject, how: Parameters<MemoryApi['testing']['foreignPurge']>[1] = {}) => act(async () => api.testing.foreignPurge(o, { device: 'Laptop', ...how }));
const exists = (id: string) => api.getDocument(id).then(() => true, () => false);
const dialog = () => screen.queryByRole('dialog', { name: 'Behalten oder endgültig löschen?' });
const line = () => [...document.querySelectorAll('.wl-conflicts__long')].map((x) => x.textContent).join('|');
const list = () => screen.queryByRole('region', { name: 'Zu entscheiden' });
const cards = () => [...document.querySelectorAll<HTMLElement>('.wl-questions > li')];
const notice = () => document.querySelector('.wl-notice--app')?.textContent ?? '';
const click = async (name: string | RegExp, root: HTMLElement = document.body) => {
  const button = within(root).getByRole('button', { name });
  act(() => button.focus());
  fireEvent.click(button);
  await pass(200);
};
const escape = async () => {
  fireEvent.keyDown(document.activeElement!, { key: 'Escape' });
  await pass(100);
};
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
const openInApp = async (title: string) => {
  await click(new RegExp(title));
  await pass(500);
};

describe('Worte', () => {
  const view = (deletedBy: string | null, editedBy: (string | null)[], title = 'Zelten', ids?: [string, string[]], kind: SyncObject['kind'] = 'document'): PurgeQuestionView => ({
    question: {
      target: { kind, id: 'geheim-1' },
      title,
      deletionUid: 'geheim-2',
      deletedBy: ids?.[0] ?? `geheim-${deletedBy}`,
      editedBy: ids?.[1] ?? editedBy.map((d) => `geheim-${d}`),
      presentHere: true,
    },
    deletedBy,
    editedBy,
    deletedAt: new Date(2026, 11, 24, 10, 5).getTime(),
    seen: 'geheim-3',
  });
  const unknown = 'einem anderen Gerät';

  it.each([
    ['dort gelöscht, hier bearbeitet', view('Laptop', [null]), '„Zelten“ wurde auf Laptop endgültig gelöscht. Unabhängig davon wurde hier etwas geändert.'],
    ['hier gelöscht, dort bearbeitet', view(null, ['Laptop']), '„Zelten“ hast du hier endgültig gelöscht. Unabhängig davon wurde auf Laptop etwas geändert.'],
    ['beides auf anderen', view('Laptop', ['Mac']), '„Zelten“ wurde auf Laptop endgültig gelöscht. Unabhängig davon wurde auf Mac etwas geändert.'],
    ['ohne Titel', view('Laptop', [null], ' '), '„Notiz ohne Titel“ wurde auf Laptop endgültig gelöscht. Unabhängig davon wurde hier etwas geändert.'],
    ['ohne Namen', view('Laptop', [null], '', undefined, 'person'), '„Person ohne Namen“ wurde auf Laptop endgültig gelöscht. Unabhängig davon wurde hier etwas geändert.'],
    ['hier und dort bearbeitet', view('Laptop', [null, 'Mac']), '„Zelten“ wurde auf Laptop endgültig gelöscht. Unabhängig davon wurde hier und auf Mac etwas geändert.'],
    ['mehrere andere', view(null, ['Handy', 'Laptop', 'Mac']), '„Zelten“ hast du hier endgültig gelöscht. Unabhängig davon wurde auf Handy, auf Laptop und auf Mac etwas geändert.'],
    ['auch auf dem löschenden', view('Laptop', [null, 'Laptop']), '„Zelten“ wurde auf Laptop endgültig gelöscht. Unabhängig davon wurde hier und dort etwas geändert.'],
    ['nur auf dem löschenden', view('Laptop', ['Laptop']), '„Zelten“ wurde auf Laptop endgültig gelöscht. Unabhängig davon wurde dort etwas geändert.'],
    ['beides hier', view(null, [null]), '„Zelten“ hast du hier endgültig gelöscht. Unabhängig davon wurde hier etwas geändert.'],
    ['unbekanntes löschte', view(unknown, [null]), '„Zelten“ wurde auf einem anderen Gerät endgültig gelöscht. Unabhängig davon wurde hier etwas geändert.'],
    ['unbekanntes bearbeitete', view(null, [unknown]), '„Zelten“ hast du hier endgültig gelöscht. Unabhängig davon wurde auf einem anderen Gerät etwas geändert.'],
    ['zwei verschiedene unbekannte', view(unknown, [unknown], 'Zelten', ['x', ['y']]), '„Zelten“ wurde auf einem anderen Gerät endgültig gelöscht. Unabhängig davon wurde auf einem weiteren Gerät etwas geändert.'],
    [
      'hier gelöscht, Titel unbekannt',
      view(null, ['Laptop'], ''),
      'Eine Notiz, die du hier endgültig gelöscht hast, wurde unabhängig davon auf Laptop geändert. Ihr Titel ist hier nicht mehr bekannt; auf dem anderen Gerät steht er in derselben Frage. Gelöscht hast du sie am Do., 24. Dez. um 10:05.',
    ],
    [
      'hier gelöscht, Name unbekannt',
      view(null, ['Laptop'], '', undefined, 'person'),
      'Eine Person, die du hier endgültig gelöscht hast, wurde unabhängig davon auf Laptop geändert. Ihr Name ist hier nicht mehr bekannt; auf dem anderen Gerät steht er in derselben Frage. Gelöscht hast du sie am Do., 24. Dez. um 10:05.',
    ],
  ])('%s', (_, v, text) => {
    expect(questionText(v)).toBe(text);
    expect(text).not.toContain('geheim');
  });

  it('auf Englisch', () => {
    setLang('en');
    expect([
      questionText(view('Laptop', [null, 'Mac'])),
      questionText(view(null, ['Laptop'])),
      questionText(view('Laptop', ['Laptop', 'Mac'], '')),
      questionText(view(null, ['Laptop'], '')),
      questionText(view(null, ['Laptop'], '', undefined, 'person')),
    ]).toEqual([
      '“Zelten” was permanently deleted on Laptop. Independently of that, something was changed here and on Mac.',
      'You permanently deleted “Zelten” here. Independently of that, something was changed on Laptop.',
      '“Untitled note” was permanently deleted on Laptop. Independently of that, something was changed there and on Mac.',
      'A note you permanently deleted here was changed independently on Laptop. Its title is no longer known here; the other device shows it in the same question. You deleted it on Thu 24 Dec at 10:05.',
      'A person you permanently deleted here was changed independently on Laptop. Their name is no longer known here; the other device shows it in the same question. You deleted it on Thu 24 Dec at 10:05.',
    ]);
  });
});

describe('Liste „Zu entscheiden“', () => {
  it('nennt auch, was hier nicht zu sehen ist; „Behalten“ bringt es zurück', async () => {
    const [a, b] = [await note(api, [p('a')], 'Zelten'), await newPerson()];
    api.testing.foreignPurge(doc(a), { device: null, editedBy: ['Laptop'], presentHere: false });
    api.testing.foreignPurge(person(b), { device: 'Laptop' });
    await open();
    await go('Sync');
    expect(cards().map((c) => c.textContent)).toEqual([
      expect.stringMatching(/^Eine Notiz, die du hier endgültig gelöscht hast, wurde unabhängig davon auf Laptop geändert\. .*Gelöscht hast du sie am .*\.Auf diesem Gerät ist die Notiz nicht zu sehen\. Behältst du sie, bleibt sie auf allen Geräten erhalten\./),
      expect.stringMatching(/^„Anna Berger“ wurde auf Laptop endgültig gelöscht\. Unabhängig davon wurde hier etwas geändert\.Behältst du die Person, bleibt sie auf allen Geräten erhalten\./),
    ]);
    expect(within(cards()[0]).queryByRole('button', { name: 'Öffnen' })).toBeNull();
    // Womit die Knöpfe zu tun haben, sagt auch das Vorleseprogramm.
    expect(within(cards()[1]).getByRole('button', { name: 'Behalten' })).toHaveAccessibleDescription(/„Anna Berger“/);
    expect(within(cards()[1]).getByRole('button', { name: 'Endgültig löschen …' })).toHaveAccessibleDescription(/„Anna Berger“/);
    await click('Behalten', cards()[0]);
    expect([await exists(a), cards().length]).toEqual([true, 1]);
    expect(screen.getByRole('heading', { name: 'Sync' })).toHaveFocus();
    await click('Öffnen', cards()[0]);
    expect(field('Vorname')).toHaveValue('Anna');
  });

  it('löscht erst nach der Rückfrage; Abbrechen und Escape entscheiden nichts', async () => {
    const id = await note(api, [p('a')], 'Zelten');
    api.testing.foreignPurge(doc(id), { device: 'Laptop' });
    const send = vi.spyOn(api, 'syncAnswerQuestion');
    await open();
    await go('Sync');
    for (const back of [() => click('Abbrechen'), escape]) {
      await click('Endgültig löschen …');
      expect(screen.getByRole('group', { name: 'Endgültig löschen bestätigen' })).toHaveTextContent(
        'Das löscht die Notiz auf allen Geräten, samt Historie, womöglich auch Änderungen, die hier noch nicht angekommen sind.',
      );
      expect(screen.getByRole('button', { name: 'Abbrechen' })).toHaveFocus();
      await back();
      expect([send.mock.calls.length, await exists(id), cards().length]).toEqual([0, true, 1]);
      expect(screen.getByRole('button', { name: 'Endgültig löschen …' })).toHaveFocus();
    }
    await click('Endgültig löschen …');
    await click('Ja, endgültig löschen');
    expect([send.mock.calls.map(([, keep]) => keep), await exists(id), list()]).toEqual([[false], false, null]);
  });

  it('bestätigt ist nur, was beim Nachfragen dastand: Kommt etwas dazu, wird neu gefragt', async () => {
    const id = await note(api, [p('a')], 'Zelten');
    api.testing.foreignPurge(doc(id), { device: 'Laptop' });
    await open();
    await go('Sync');
    await click('Endgültig löschen …');
    await act(async () => api.testing.foreignEdit(id, [p('a', 'neu von dort')], 'Mac'));
    await pass(200);
    await click('Ja, endgültig löschen');
    expect(await exists(id)).toBe(true);
    expect(document.querySelector('.wl-sync')).toHaveTextContent('Hier hat sich inzwischen etwas geändert. Bitte noch einmal ansehen.');
    expect(screen.queryByRole('button', { name: 'Ja, endgültig löschen' })).toBeNull();
    await click('Endgültig löschen …');
    await click('Ja, endgültig löschen');
    expect(await exists(id)).toBe(false);
  });

  it('dort schon entschieden: ein klarer Satz, kein Rohfehler', async () => {
    const id = await note(api, [p('a')], 'Zelten');
    api.testing.foreignPurge(doc(id), { device: 'Laptop' });
    await open();
    await go('Sync');
    vi.spyOn(api, 'syncAnswerQuestion').mockRejectedValueOnce(syncError('settled', 'Das ist schon entschieden.'));
    await click('Behalten');
    expect(document.querySelector('.wl-sync .wl-notice:not(.wl-sync__test)')).toHaveTextContent(/^Das ist schon entschieden\./);
  });

  it('ein anderer Fehler steht dabei, und die nächste Antwort geht; doppelt gesendet wird nichts', async () => {
    const id = await note(api, [p('a')], 'Zelten');
    api.testing.foreignPurge(doc(id), { device: 'Laptop' });
    await open();
    await go('Sync');
    const send = vi.spyOn(api, 'syncAnswerQuestion').mockRejectedValueOnce(new Error('voll'));
    await click('Endgültig löschen …');
    await click('Ja, endgültig löschen');
    expect(within(cards()[0]).getByRole('alert')).toHaveTextContent('Das hat nicht geklappt: voll');
    expect(await exists(id)).toBe(true);
    const keep = within(cards()[0]).getByRole('button', { name: 'Behalten' });
    fireEvent.click(keep);
    fireEvent.click(keep);
    await pass(200);
    expect([send.mock.calls.length, list()]).toEqual([2, null]);
  });

  it('steht der letzte Text der Notiz noch nirgends, wird nicht gelöscht', async () => {
    const id = await note(api, [p('a')], 'Zelten');
    api.testing.foreignPurge(doc(id), { device: 'Laptop' });
    await open();
    await openInApp('Zelten');
    editorIn().cursor('a');
    editorIn().type(' neu');
    const save = vi.spyOn(api, 'saveDocument').mockRejectedValue(new Error('voll'));
    await go('Sync');
    await click('Endgültig löschen …');
    await click('Ja, endgültig löschen');
    expect(within(cards()[0]).getByRole('alert')).toHaveTextContent('Deine letzte Eingabe ließ sich nicht speichern. Weile hat sie noch, aber nur bis zum Beenden.');
    expect(await exists(id)).toBe(true);
    save.mockRestore();
  });

  it.each(['Text', 'Titel', 'Person'])('%s ging beim Verlassen nicht zu speichern: erst kopieren, dann geht Löschen', async (what) => {
    const id = what === 'Person' ? await newPerson() : await note(api, [p('a')], 'Zelten');
    const target = what === 'Person' ? person(id) : doc(id);
    api.testing.foreignPurge(target, { device: 'Laptop' });
    const clip = vi.fn(async (_: string) => {});
    Object.assign(navigator, { clipboard: { writeText: clip } });
    await open();
    await go('Sync');
    await click('Öffnen');
    await pass(500);
    const fail = vi.spyOn(api, ({ Text: 'saveDocument', Titel: 'setTitle', Person: 'updatePerson' } as const)[what]!).mockRejectedValue(new Error('voll'));
    if (what === 'Text') {
      editorIn().cursor('a');
      editorIn().type(' neu');
    } else if (what === 'Titel') fireEvent.change(screen.getByLabelText('Titel'), { target: { value: 'a neu' } });
    else type('Firma', 'a neu');
    await go('Sync');
    fail.mockRestore();
    keepLost({ title: 'Andere', text: 'bleibt' }, 'andere');
    await click('Endgültig löschen …');
    await click('Ja, endgültig löschen');
    expect(within(cards()[0]).getByRole('alert')).toHaveTextContent('Deine letzte Eingabe ließ sich nicht speichern. Weile hat sie noch, aber nur bis zum Beenden.');
    expect((await api.syncQuestions()).length).toBe(1);
    await click('Text kopieren', cards()[0]);
    expect(clip.mock.lastCall![0]).toContain('a neu');
    expect(clip.mock.lastCall![0]).not.toContain('bleibt');
    expect(cards()[0]).toHaveTextContent('Kopiert.');
    // Noch einmal gedrückt, steht wieder dasselbe in der Zwischenablage.
    await click('Text kopieren', cards()[0]);
    expect(clip.mock.lastCall![0]).toContain('a neu');
    await click('Endgültig löschen …');
    await click('Ja, endgültig löschen');
    expect(await api.syncQuestions()).toEqual([]);
    expect(unsavedTexts()).toEqual([{ title: 'Andere', text: 'bleibt' }]);
  });

  it('Kopieren scheitert: Der Text bleibt, steht zum Markieren da und lässt sich nach Rückfrage verwerfen', async () => {
    const id = await note(api, [p('a')], 'Zelten');
    api.testing.foreignPurge(doc(id), { device: 'Laptop' });
    Object.assign(navigator, { clipboard: { writeText: vi.fn(async () => Promise.reject(new Error('verboten'))) } });
    const others = { title: 'Andere', text: 'bleibt' };
    keepLost({ title: 'Zelten', text: 'a neu' }, id);
    keepLost(others, 'andere');
    await open();
    await go('Sync');
    const remove = async () => {
      await click('Endgültig löschen …');
      await click('Ja, endgültig löschen');
    };
    await remove();
    expect([screen.queryByRole('textbox', { name: 'Nicht gespeicherter Text' }), screen.queryByRole('button', { name: 'Text verwerfen' })]).toEqual([null, null]);
    await click('Text kopieren');
    expect(cards()[0]).toHaveTextContent('Kopieren ging nicht.');
    const field = screen.getByRole('textbox', { name: 'Nicht gespeicherter Text' });
    expect(field).toHaveValue('Zelten\n\na neu');
    expect(field).toHaveAttribute('readonly');
    expect(unsavedTexts()).toHaveLength(2);
    await click('Text verwerfen');
    await click('Abbrechen');
    expect(unsavedTexts()).toHaveLength(2);
    await click('Text verwerfen');
    await click('Ja, verwerfen');
    expect(unsavedTexts()).toEqual([others]);
    expect(cards()[0]).toHaveTextContent('Text verworfen.');
    expect(within(cards()[0]).queryByRole('button', { name: /^Text/ })).toBeNull();
    expect(cards()[0].contains(document.activeElement)).toBe(true);
    await remove();
    expect(await api.syncQuestions()).toEqual([]);
  });

  it('im Dialog kopiert: In der Notiz dahinter bleibt nichts davon stehen', async () => {
    const id = await note(api, [p('a')], 'Zelten');
    api.testing.foreignPurge(doc(id), { device: 'Laptop' });
    Object.assign(navigator, { clipboard: { writeText: vi.fn(async () => {}) } });
    keepLost({ title: 'Zelten', text: 'a neu' }, id);
    const { container } = await openNote(api, id);
    expect(container.querySelector('.wl-notice--lost')).not.toBeNull();
    await click(/^Ansehen/);
    await click('Endgültig löschen …', dialog()!);
    await click('Ja, endgültig löschen', dialog()!);
    await click('Text kopieren', dialog()!);
    expect(dialog()).toHaveTextContent('Kopiert.');
    expect(container.querySelector('.wl-notice--lost')).toBeNull();
  });

  it('scheitert das Speichern des alten Editors, gilt das nicht für das Neue im nächsten', async () => {
    const id = await note(api, [p('a')], 'Zelten');
    await pass(1000);
    await api.saveDocument(id, [p('a', 'zwei')]);
    const { container, editor } = await openNote(api, id);
    editor().cursor('a');
    fireEvent.keyDown(editor().dom, { key: 'h', ctrlKey: true, shiftKey: true });
    await pass(200);
    // Während die ältere Fassung zurückkommt, wird noch getippt.
    const restore = api.restoreBlock;
    let go = () => {};
    api.restoreBlock = async (...args) => {
      await new Promise<void>((yes) => (go = yes));
      return restore(...args);
    };
    await click(/Wiederherstellen|wiederherstellen/);
    editor().type(' alt');
    let refuse!: (e: Error) => void;
    const store = api.saveDocument;
    const save = vi.spyOn(api, 'saveDocument').mockImplementationOnce(() => new Promise((_, no) => (refuse = no)));
    await act(async () => go());
    await pass(100);
    expect(save).toHaveBeenCalledTimes(1);
    editorIn(container).cursor('a');
    editorIn(container).type(' neu');
    let accept = () => {};
    save.mockImplementationOnce(async (...args) => {
      await new Promise<void>((yes) => (accept = yes));
      return store(...args);
    });
    await act(async () => refuse(new Error('voll')));
    expect([saveState(), save.mock.calls.length]).toEqual(['saving', 2]);
    await act(async () => accept());
    await pass(100);
    expect([saveState(), unsavedTexts()]).toEqual(['saved', [{ title: 'Zelten', text: 'zwei alt' }]]);
    expect(JSON.stringify((await api.getDocument(id)).blocks)).toContain(' neu');
  });

  /** Tippt, während der Editor neu aufgebaut wird (ältere Fassung eines Blocks), und das Speichern davon scheitert. */
  const lose = async (text: string) => {
    editorIn().cursor('a');
    fireEvent.keyDown(editorIn().dom, { key: 'h', ctrlKey: true, shiftKey: true });
    await pass(200);
    const restore = api.restoreBlock;
    let go = () => {};
    api.restoreBlock = async (...args) => {
      await new Promise<void>((yes) => (go = yes));
      return restore(...args);
    };
    await act(async () => fireEvent.click(screen.getAllByRole('button', { name: /wiederherstellen/i })[0]));
    editorIn().type(text);
    const save = vi.spyOn(api, 'saveDocument').mockRejectedValueOnce(new Error('voll'));
    await act(async () => go());
    await pass(3000);
    save.mockRestore();
    api.restoreBlock = restore;
  };

  describe.each(['Notiz', 'Notizfenster'])('noch einmal verloren, in derselben offenen Ansicht: %s', (where) => {
    const show = async () => {
      await import('../editor/Editor');
      const id = await note(api, [p('a')], 'Zelten');
      await pass(1000);
      await api.saveDocument(id, [p('a', 'zwei')]);
      if (where === 'Notiz') await openNote(api, id);
      else render(<DocWindow api={noteWindowApi(api)} id={id} onClose={() => {}} />);
      await pass(500);
    };
    const box = () => document.querySelector<HTMLElement>('.wl-notice--lost')!;
    const sentence = where === 'Notiz' ? 'Weile hat sie noch, aber nur bis zum Beenden.' : 'Dieses Fenster hat sie noch, aber nur, bis du es schließt.';

    it('nach dem Verwerfen sind Text und Knöpfe wieder da', async () => {
      Object.assign(navigator, { clipboard: { writeText: vi.fn(async () => Promise.reject(new Error('verboten'))) } });
      await show();
      await lose(' eins');
      expect(box()).toHaveTextContent(`Deine letzte Eingabe ließ sich nicht speichern. ${sentence} Kopiere den Text`);
      await click('Text kopieren');
      await click('Text verwerfen');
      await click('Ja, verwerfen');
      expect(box()).toHaveTextContent(/^Text verworfen\.$/);
      await lose(' nochmal');
      expect(box()).toHaveTextContent(sentence);
      expect(box()).not.toHaveTextContent('Text verworfen.');
      await click('Text kopieren');
      expect((screen.getByRole('textbox', { name: 'Nicht gespeicherter Text' }) as HTMLTextAreaElement).value).toMatch(/ nochmal$/);
      expect(screen.getByRole('button', { name: 'Text verwerfen' })).toBeInTheDocument();
    });

    it('nach dem Kopieren steht nicht mehr „Kopiert.“ daneben', async () => {
      const writeText = vi.fn(async (_: string) => {});
      Object.assign(navigator, { clipboard: { writeText } });
      await show();
      await lose(' eins');
      await click('Text kopieren');
      expect(box()).toHaveTextContent('Kopiert.');
      await lose(' nochmal');
      expect(box()).toHaveTextContent(sentence);
      expect(box()).not.toHaveTextContent('Kopiert.');
      await click('Text kopieren');
      expect(writeText.mock.lastCall![0]).toMatch(/ nochmal$/);
      expect(box()).toHaveTextContent('Kopiert.');
      expect(unsavedTexts()).toEqual([]);
    });
  });

  it('geht beim Kopieren noch ein Text verloren, bleibt er', async () => {
    const id = await note(api, [p('a')], 'Zelten');
    let done = () => {};
    Object.assign(navigator, { clipboard: { writeText: () => new Promise<void>((yes) => (done = yes)) } });
    const [first, second] = [{ title: 'Zelten', text: 'eins' }, { title: 'Zelten', text: 'zwei' }];
    keepLost(first, id);
    await openNote(api, id);
    await click('Text kopieren');
    await act(async () => keepLost(second, id));
    await act(async () => done());
    expect(unsavedTexts()).toEqual([second]);
    expect(screen.getByRole('button', { name: 'Text kopieren' })).toBeInTheDocument();
    expect(document.querySelector('.wl-notice--lost')).not.toHaveTextContent('Kopiert.');
  });

  it('auch der Dialog im Notizfenster sagt, wie lange der Text noch da ist', async () => {
    await import('../editor/Editor');
    const id = await note(api, [p('a')], 'Zelten');
    api.testing.foreignPurge(doc(id), { device: 'Laptop' });
    keepLost({ title: 'Zelten', text: 'eins' }, id);
    render(<DocWindow api={noteWindowApi(api)} id={id} onClose={() => {}} />);
    await pass(300);
    await click(/^Ansehen/);
    await click('Endgültig löschen …', dialog()!);
    await click('Ja, endgültig löschen', dialog()!);
    expect(dialog()).toHaveTextContent('Dieses Fenster hat sie noch, aber nur, bis du es schließt.');
  });

  it('„Im Hauptfenster öffnen“ schließt das Notizfenster nicht, solange es noch Text hat', async () => {
    await import('../editor/Editor');
    const id = await note(api, [p('a')], 'Zelten');
    const [onClose, showInMain] = [vi.fn(), vi.spyOn(api, 'showInMain').mockResolvedValue(undefined)];
    render(<DocWindow api={noteWindowApi(api)} id={id} onClose={onClose} />);
    await pass(300);
    const fail = vi.spyOn(api, 'saveDocument').mockRejectedValue(new Error('voll'));
    editorIn().cursor('a');
    editorIn().type(' neu');
    const kept = async () => {
      await click('Im Hauptfenster öffnen');
      expect([onClose.mock.calls.length, showInMain.mock.calls.length]).toEqual([0, 0]);
      expect(document.querySelector('.wl-error')).toHaveTextContent('Deine letzte Eingabe ließ sich nicht speichern. Dieses Fenster hat sie noch, aber nur, bis du es schließt.');
    };
    await kept(); // steht noch im Editor
    fail.mockRestore();
    await act(async () => keepLost({ title: 'Zelten', text: 'eins' }, id));
    await kept(); // aufgehoben
    await act(async () => clearLost());
    await click('Im Hauptfenster öffnen');
    expect([onClose.mock.calls.length, showInMain.mock.calls.length]).toEqual([1, 1]);
  });

  it('läuft das Speichern beim Verlassen noch, wartet das Löschen; scheitert es dann, wird nicht gelöscht', async () => {
    const id = await note(api, [p('a')], 'Zelten');
    api.testing.foreignPurge(doc(id), { device: 'Laptop' });
    await open();
    await openInApp('Zelten');
    editorIn().cursor('a');
    editorIn().type(' neu');
    let refuse!: (e: Error) => void;
    vi.spyOn(api, 'saveDocument').mockImplementation(() => new Promise((_, no) => (refuse = no)));
    const send = vi.spyOn(api, 'syncAnswerQuestion');
    await go('Sync');
    await click('Endgültig löschen …');
    await click('Ja, endgültig löschen');
    expect(send).not.toHaveBeenCalled();
    refuse(new Error('voll'));
    await pass(200);
    expect(send).not.toHaveBeenCalled();
    expect(within(cards()[0]).getByRole('alert')).toHaveTextContent('Deine letzte Eingabe ließ sich nicht speichern. Weile hat sie noch, aber nur bis zum Beenden.');
  });

  it('nach dem Verlassen mit gescheitertem Speichern: Wieder geöffnet, gibt es keinen toten Knopf, und der Text lässt sich kopieren', async () => {
    const id = await note(api, [p('a')], 'Zelten');
    const anna = await newPerson();
    await open();
    await openInApp('Zelten');
    editorIn().cursor('a');
    editorIn().type(' neu');
    fireEvent.change(screen.getByLabelText('Titel'), { target: { value: 'Zelten neu' } });
    const fail = [vi.spyOn(api, 'saveDocument').mockRejectedValue(new Error('voll')), vi.spyOn(api, 'setTitle').mockRejectedValue(new Error('voll'))];
    await go('Sync');
    fail.forEach((f) => f.mockRestore());
    const view = await openNote(api, id);
    expect(within(view.container).getByRole('button', { name: 'Gespeichert' })).toBeDisabled();
    expect(within(view.container).getByRole('button', { name: 'Text kopieren' })).toBeInTheDocument();
    expect(view.container).toHaveTextContent('Deine letzte Eingabe ließ sich nicht speichern. Weile hat sie noch, aber nur bis zum Beenden.');
    view.unmount();
    const page = await openPerson(api, anna);
    expect(within(page.container).queryByRole('button', { name: 'Text kopieren' })).toBeNull();
    type('Firma', 'Neu GmbH');
    const failed = vi.spyOn(api, 'updatePerson').mockRejectedValue(new Error('voll'));
    page.unmount();
    await pass(100);
    failed.mockRestore();
    expect(within((await openPerson(api, anna)).container).getByRole('button', { name: 'Text kopieren' })).toBeInTheDocument();
  });

  it('liegt sie im Papierkorb, sagt es der Satz zu „Behalten“', async () => {
    const [id, anna] = [await note(api, [p('a')], 'Zelten'), await newPerson()];
    await api.trash(id);
    await api.trashPerson(anna);
    for (const o of [doc(id), person(anna)]) api.testing.foreignPurge(o, { device: 'Laptop' });
    await open();
    await go('Sync');
    expect(cards().map((c) => c.querySelector('.wl-hint')!.textContent)).toEqual([
      'Behältst du die Notiz, bleibt sie auf allen Geräten im Papierkorb erhalten.',
      'Behältst du die Person, bleibt sie auf allen Geräten im Papierkorb erhalten.',
    ]);
  });

  it('eine gehaltene Eingabetaste antwortet nicht', async () => {
    const id = await note(api, [p('a')], 'Zelten');
    api.testing.foreignPurge(doc(id), { device: 'Laptop' });
    await open();
    await go('Sync');
    const press = (name: string, repeat: boolean) => fireEvent.keyDown(screen.getByRole('button', { name }), { key: 'Enter', repeat });
    expect([press('Behalten', false), press('Behalten', true), press('Endgültig löschen …', true)]).toEqual([true, false, false]);
  });

  it('dauert die Antwort, steht da, dass etwas geschieht; der alte Fehler ist weg', async () => {
    const id = await note(api, [p('a')], 'Zelten');
    api.testing.foreignPurge(doc(id), { device: 'Laptop' });
    await open();
    await go('Sync');
    const send = vi.spyOn(api, 'syncAnswerQuestion').mockRejectedValueOnce(new Error('voll'));
    await click('Behalten');
    expect(within(cards()[0]).getByRole('alert')).toHaveTextContent('voll');
    send.mockImplementationOnce(() => new Promise(() => {}));
    await click('Behalten');
    expect(within(cards()[0]).queryByRole('alert')).toBeNull();
    expect(within(cards()[0]).getByRole('status')).toHaveTextContent('Einen Moment …');
  });

  it('lässt sie sich nicht laden, steht das da', async () => {
    api.testing.foreignPurge(doc(await note(api, [p('a')], 'Zelten')), { device: 'Laptop' });
    await open();
    vi.spyOn(api, 'syncQuestions').mockRejectedValueOnce(new Error('kaputt'));
    await go('Sync');
    expect(within(list()!).getByRole('alert')).toHaveTextContent('Die Löschfragen konnten nicht geladen werden: kaputt');
    await click('Erneut versuchen');
    expect(cards()).toHaveLength(1);
  });
});

describe('In der offenen Notiz', () => {
  it('Zeile und Dialog; „Behalten“ hat den Fokus und lässt die Notiz stehen', async () => {
    const id = await note(api, [p('a')], 'Zelten');
    api.testing.foreignPurge(doc(id), { device: 'Laptop' });
    const e = (await openNote(api, id)).editor();
    expect(line()).toBe('Behalten oder löschen?|Ansehen');
    await click(/^Ansehen/);
    expect(dialog()).toHaveTextContent('„Zelten“ wurde auf Laptop endgültig gelöscht. Unabhängig davon wurde hier etwas geändert.');
    expect(within(dialog()!).getByRole('button', { name: 'Behalten' })).toHaveFocus();
    await escape();
    expect([dialog(), (await api.syncQuestions()).length, line()]).toEqual([null, 1, 'Behalten oder löschen?|Ansehen']);
    expect(screen.getByRole('button', { name: /^Ansehen/ })).toHaveFocus();
    await click(/^Ansehen/);
    await click('Behalten', dialog()!);
    expect([dialog(), await api.syncQuestions(), line(), e.text('a')]).toEqual([null, [], '', 'a']);
    expect(document.activeElement).toBe(e.dom);
  });

  it('Escape in der Rückfrage führt zur Frage zurück; gelöscht zeigt die Notiz, was geschah', async () => {
    const id = await note(api, [p('a')], 'Zelten');
    api.testing.foreignPurge(doc(id), { device: 'Laptop' });
    await openNote(api, id);
    await click(/^Ansehen/);
    await click('Endgültig löschen …');
    await escape();
    expect([dialog() !== null, await exists(id)]).toEqual([true, true]);
    await click('Endgültig löschen …');
    await click('Ja, endgültig löschen');
    await pass(2000);
    expect([dialog(), await exists(id)]).toEqual([null, false]);
    expect(screen.getByText('Dieses Dokument wurde endgültig gelöscht und lässt sich nicht mehr öffnen.')).toBeInTheDocument();
  });

  it('eben Getipptes zählt mit: Es ist gespeichert, bevor gefragt wird, und überlebt „Behalten“', async () => {
    const id = await note(api, [p('a')], 'Zelten');
    api.testing.foreignPurge(doc(id), { device: 'Laptop' });
    const e = (await openNote(api, id)).editor();
    e.cursor('a');
    e.type(' neu');
    const order: string[] = [];
    const [save, ask] = [api.saveDocument, api.syncQuestions];
    api.saveDocument = async (...args) => (order.push('speichern'), save(...args));
    api.syncQuestions = async () => (order.push('fragen'), ask());
    await click(/^Ansehen/);
    expect(order.slice(0, 2)).toEqual(['speichern', 'fragen']);
    await click('Behalten', dialog()!);
    expect((await api.getDocument(id)).blocks[0].content).toMatchObject([{ text: 'a neu' }]);
  });

  it('kommt nach dem Öffnen des Dialogs noch eine Eingabe dazu, wird sie erst gespeichert und dann neu gefragt', async () => {
    const id = await note(api, [p('a')], 'Zelten');
    api.testing.foreignPurge(doc(id), { device: 'Laptop' });
    const e = (await openNote(api, id)).editor();
    await click(/^Ansehen/);
    await click('Endgültig löschen …');
    e.cursor('a');
    e.type(' neu');
    fireEvent.click(screen.getByRole('button', { name: 'Ja, endgültig löschen' }));
    await pass(500);
    expect((await api.getDocument(id)).blocks[0].content).toMatchObject([{ text: 'a neu' }]);
    expect(within(dialog()!).getByRole('alert')).toHaveTextContent('Hier hat sich inzwischen etwas geändert. Bitte noch einmal ansehen.');
    expect(within(dialog()!).getByRole('button', { name: 'Behalten' })).toHaveFocus();
    await click('Endgültig löschen …');
    await click('Ja, endgültig löschen');
    expect(await exists(id)).toBe(false);
  });

  it('lässt sich nichts speichern, gibt es keine Antwort, und die Eingabe bleibt', async () => {
    const id = await note(api, [p('a')], 'Zelten');
    api.testing.foreignPurge(doc(id), { device: 'Laptop' });
    const { editor, errors } = await openNote(api, id);
    const e = editor();
    e.cursor('a');
    e.type(' neu');
    const save = vi.spyOn(api, 'saveDocument').mockRejectedValue(new Error('voll'));
    await click(/^Ansehen/);
    expect([dialog(), e.text('a')]).toEqual([null, 'a neu']);
    expect(errors.at(-1)).toMatch(/^Deine letzte Eingabe ließ sich nicht speichern/);
    save.mockRestore();
    // Erst im letzten Augenblick: Auch dann wird nicht gelöscht.
    await click(/^Ansehen/);
    await click('Endgültig löschen …');
    const again = vi.spyOn(api, 'saveDocument').mockRejectedValue(new Error('voll'));
    e.type('er');
    await click('Ja, endgültig löschen');
    expect(within(dialog()!).getByRole('alert')).toHaveTextContent('Deine letzte Eingabe ließ sich nicht speichern.');
    expect([await exists(id), e.text('a')]).toEqual([true, 'a neuer']);
    again.mockRestore();
  });

  it('ein früher verlorener Text hält im Dialog nur das Löschen auf, bis er kopiert ist', async () => {
    const id = await note(api, [p('a')], 'Zelten');
    api.testing.foreignPurge(doc(id), { device: 'Laptop' });
    Object.assign(navigator, { clipboard: { writeText: async () => {} } });
    keepLost({ title: 'Zelten', text: 'verloren' }, id);
    await openNote(api, id);
    await click(/^Ansehen/);
    await click('Endgültig löschen …');
    await click('Ja, endgültig löschen');
    expect(await exists(id)).toBe(true);
    await click('Text kopieren', dialog()!);
    expect(dialog()!.contains(document.activeElement)).toBe(true);
    await click('Endgültig löschen …');
    await click('Ja, endgültig löschen');
    expect(await exists(id)).toBe(false);
  });

  it('während die Antwort läuft, schließt Escape nichts und entscheidet nichts', async () => {
    const id = await note(api, [p('a')], 'Zelten');
    api.testing.foreignPurge(doc(id), { device: 'Laptop' });
    await openNote(api, id);
    await click(/^Ansehen/);
    let done = () => {};
    const send = vi.spyOn(api, 'syncAnswerQuestion').mockImplementationOnce(() => new Promise<void>((_, no) => (done = () => no(new Error('voll')))));
    await click('Endgültig löschen …');
    await click('Ja, endgültig löschen');
    await escape();
    expect([dialog() !== null, screen.queryByRole('group', { name: 'Endgültig löschen bestätigen' }) !== null]).toEqual([true, true]);
    await act(async () => done());
    await pass(100);
    expect([send.mock.calls.length, await exists(id)]).toEqual([1, true]);
    send.mockImplementationOnce(() => new Promise(() => {}));
    await click('Behalten', dialog()!);
    await escape();
    expect(dialog()).not.toBeNull();
  });

  it('eine gehaltene Eingabetaste, die den Dialog öffnete, antwortet darin nicht', async () => {
    const id = await note(api, [p('a')], 'Zelten');
    await clash(api, id, { a: p('a', 'dort') }, { a: p('a', 'hier') });
    await openNote(api, id);
    await click(/^Ansehen/);
    const take = screen.getAllByRole('button', { name: 'Diese Fassung nehmen' })[0];
    expect([fireEvent.keyDown(take, { key: 'Enter' }), fireEvent.keyDown(take, { key: 'Enter', repeat: true })]).toEqual([true, false]);
  });

  it('eine ältere Liste, die später ankommt, bringt die Zeile nicht zurück; eine andere Notiz fängt ohne an', async () => {
    const [id, other] = [await note(api, [p('a')], 'Zelten'), await note(api, [p('a')], 'Andere')];
    api.testing.foreignPurge(doc(id), { device: 'Laptop' });
    const view = await openNote(api, id);
    expect(line()).not.toBe('');
    const ask = api.syncQuestions;
    const old = await ask();
    let late = () => {};
    api.syncQuestions = () => new Promise((yes) => (late = () => yes(old)));
    await act(async () => api.emit('sync-changed'));
    api.syncQuestions = ask;
    await act(async () => api.testing.decidedThere(id, true));
    await pass(100);
    await act(async () => late());
    await pass(100);
    expect(line()).toBe('');
    await purge(doc(id));
    await pass(100);
    expect(line()).not.toBe('');
    api.syncQuestions = () => new Promise(() => {});
    view.rerender(<DocumentView {...view.props} id={other} />);
    await pass(100);
    expect(line()).toBe('');
  });

  it('inzwischen dort entschieden: sagt es und schließt', async () => {
    const id = await note(api, [p('a')], 'Zelten');
    api.testing.foreignPurge(doc(id), { device: 'Laptop' });
    const { errors } = await openNote(api, id);
    await click(/^Ansehen/);
    await act(async () => api.testing.decidedThere(id, true));
    await pass(200);
    await click('Behalten', dialog()!);
    expect([dialog(), errors, line()]).toEqual([null, ['Das ist schon entschieden.'], '']);
  });

  it('dort gelöscht bei offenem Dialog: Er geht zu, und die App ist wieder frei', async () => {
    for (const kind of ['Frage', 'Konflikt']) {
      const id = await note(api, [p('a')], 'Zelten');
      await clash(api, id, { a: p('a', 'dort') }, { a: p('a', 'hier') });
      if (kind === 'Frage') api.testing.foreignPurge(doc(id), { device: 'Laptop' });
      const covered = vi.fn();
      await openNote(api, id, { onCover: covered });
      await click(/^Ansehen/);
      if (kind === 'Frage') {
        fireEvent.click(screen.getByRole('menuitem', { name: 'Behalten oder löschen?' }));
        await pass(200);
      }
      expect(covered).toHaveBeenLastCalledWith(true);
      await act(async () => api.testing.decidedThere(id, false));
      await pass(2000);
      expect(screen.getByText(/Dokument wurde endgültig gelöscht/)).toBeInTheDocument();
      expect([screen.queryByRole('dialog'), covered.mock.lastCall]).toEqual([null, [false]]);
      cleanup();
    }
  });

  it('kommt an, während getippt wird: Die Zeile erscheint, das Getippte bleibt; dort entschieden, geht sie', async () => {
    const id = await note(api, [p('a')], 'Zelten');
    const e = (await openNote(api, id)).editor();
    e.cursor('a');
    e.type(' neu');
    await purge(doc(id));
    await pass(100);
    expect([line(), e.text('a'), e.where()]).toEqual(['Behalten oder löschen?|Ansehen', 'a neu', { id: 'a', offset: 5 }]);
    await act(async () => api.testing.decidedThere(id, true));
    await pass(2000);
    expect([line(), e.text('a')]).toEqual(['', 'a neu']);
  });

  it('dort gelöscht, während hier Ungespeichertes steht: Der Text lässt sich kopieren', async () => {
    const id = await note(api, [p('a')], 'Zelten');
    api.testing.foreignPurge(doc(id), { device: 'Laptop' });
    const e = (await openNote(api, id)).editor();
    e.cursor('a');
    e.type(' neu');
    await act(async () => api.testing.decidedThere(id, false));
    await pass(3000);
    expect(screen.getByText(/Dokument wurde endgültig gelöscht/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Text kopieren' })).toBeInTheDocument();
  });

  it('Frage und Konflikte zugleich: ein Knopf, beides erreichbar', async () => {
    const id = await note(api, [p('a')], 'Zelten');
    await clash(api, id, { a: p('a', 'dort') }, { a: p('a', 'hier') });
    api.testing.foreignPurge(doc(id), { device: 'Laptop' });
    await openNote(api, id);
    expect(document.querySelectorAll('.wl-conflicts')).toHaveLength(1);
    expect(line()).toBe('Behalten oder löschen? Dazu 1 Stelle|Ansehen');
    const items = async () => {
      await click('Ansehen: 2 offen');
      return screen.getAllByRole('menuitem').map((x) => x.textContent);
    };
    expect(await items()).toEqual(['Behalten oder löschen?', '1 Stelle auf zwei Geräten geändert']);
    fireEvent.click(screen.getByRole('menuitem', { name: /1 Stelle/ }));
    await pass(200);
    expect(screen.getByRole('dialog', { name: 'Auf zwei Geräten geändert' })).toBeInTheDocument();
    await escape();
    await items();
    fireEvent.click(screen.getByRole('menuitem', { name: 'Behalten oder löschen?' }));
    await pass(200);
    await click('Behalten', dialog()!);
    expect(line()).toBe('1 Stelle auf zwei Geräten geändert|Ansehen');
  });

  it('auch im Papierkorb und bei offener Historie', async () => {
    const id = await note(api, [p('a')], 'Zelten');
    await api.trash(id);
    api.testing.foreignPurge(doc(id), { device: 'Laptop' });
    await openNote(api, id);
    expect(screen.getByRole('button', { name: /^Ansehen/ })).toHaveTextContent('Ansehen Löschfrage');
    expect(line()).toBe('Behalten oder löschen?|Ansehen');
    await click('Historie');
    expect(line()).toBe('Behalten oder löschen?|Ansehen');
  });

  it('auf Englisch', async () => {
    const id = await note(api, [p('a')], 'Camping');
    api.testing.foreignPurge(doc(id), { device: 'Laptop' });
    setLang('en');
    await openNote(api, id);
    expect(line()).toBe('Keep or delete?|View');
    await click(/^View/);
    await click('Delete permanently …');
    expect(screen.getByRole('group', { name: 'Confirm permanent deletion' })).toHaveTextContent(
      'This deletes the note on all devices, including the history and possibly changes that have not arrived here yet.',
    );
  });
});

describe('Person', () => {
  it('Zeile, Rückfrage und Löschen; eben Getipptes zählt mit', async () => {
    const id = await newPerson();
    api.testing.foreignPurge(person(id), { device: 'Laptop' });
    await openPerson(api, id);
    expect(line()).toBe('Behalten oder löschen?|Ansehen');
    type('Firma', 'Neu GmbH');
    await click(/^Ansehen/);
    expect((await api.getPerson(id)).company).toBe('Neu GmbH');
    await click('Endgültig löschen …');
    expect(screen.getByRole('group', { name: 'Endgültig löschen bestätigen' })).toHaveTextContent(
      'Das löscht die Person auf allen Geräten, samt Historie, womöglich auch Änderungen, die hier noch nicht angekommen sind.',
    );
    type('Firma', 'Noch neuer');
    await click('Ja, endgültig löschen');
    expect([(await api.getPerson(id)).company, dialog() !== null]).toEqual(['Noch neuer', true]);
    await click('Endgültig löschen …');
    await click('Ja, endgültig löschen');
    await pass(1000);
    expect(dialog()).toBeNull();
    expect(screen.getByText(/Diese Person wurde endgültig gelöscht/)).toBeInTheDocument();
  });

  it('dort gelöscht bei offenem Dialog: Er geht zu, und die App ist wieder frei', async () => {
    const id = await newPerson();
    api.testing.foreignPurge(person(id), { device: 'Laptop' });
    const covered = vi.fn();
    await openPerson(api, id, { onCover: covered });
    await click(/^Ansehen/);
    await act(async () => api.testing.decidedThere(id, false));
    await pass(1000);
    expect([dialog(), covered.mock.lastCall]).toEqual([null, [false]]);
  });
});

describe('Meldungen im Hauptfenster', () => {
  it('eine neue Frage: Meldung mit „Ansehen“, kein Dialog; dieselbe nicht noch einmal', async () => {
    const id = await note(api, [p('a')], 'Zelten');
    const [listen, handlers] = [api.onSyncNotice, [] as Parameters<MemoryApi['onSyncNotice']>[0][]];
    api.onSyncNotice = (h) => (handlers.push(h), listen(h));
    await open();
    await purge(doc(id));
    await pass(200);
    expect(notice()).toMatch(/^„Zelten“ wurde auf Laptop endgültig gelöscht\. Unabhängig davon wurde hier etwas geändert\.Ansehen/);
    expect(screen.queryByRole('dialog')).toBeNull();
    await click('Hinweis schließen');
    await act(async () => api.emit('sync-changed'));
    await act(async () => api.testing.foreignEdit(id, [p('a', 'x')], 'Mac'));
    await act(async () => handlers.forEach((h) => h({ kind: 'question', object: doc(id) } as never)));
    await pass(500);
    expect(notice()).toBe('');
    // Eine neue Löschung ist eine neue Frage.
    await purge(doc(id));
    await pass(200);
    await click('Ansehen');
    expect([notice(), cards().length]).toEqual(['', 1]);
  });

  it('steht die Notiz offen, rückt die Meldung den Text nicht', async () => {
    const id = await note(api, [p('a')], 'Zelten');
    await open();
    await openInApp('Zelten');
    await purge(doc(id));
    await pass(200);
    expect(document.querySelector('.wl-notice--app')).toHaveClass('wl-notice--float');
    expect(line()).toBe('Behalten oder löschen?|Ansehen');
  });

  it('mehrere auf einmal: eine Meldung mit der Zahl', async () => {
    const ids = [await note(api, [p('a')], 'Eins'), await note(api, [p('a')], 'Zwei')];
    const anna = await newPerson();
    await open();
    await act(async () => {
      for (const id of ids) api.testing.foreignPurge(doc(id), { device: 'Laptop' });
      api.testing.foreignPurge(person(anna), { device: 'Laptop' });
    });
    await pass(200);
    expect(document.querySelectorAll('.wl-notice--app')).toHaveLength(1);
    expect(notice()).toMatch(/^3 Notizen oder Personen wurden auf einem Gerät endgültig gelöscht und unabhängig davon geändert\. Du entscheidest, was bleibt\.Ansehen/);
  });

  it('beim Start schon offene melden sich nicht', async () => {
    api.testing.foreignPurge(doc(await note(api, [p('a')], 'Zelten')), { device: 'Laptop' });
    await open();
    await pass(1000);
    expect(notice()).toBe('');
  });

  it('das Notizfenster zeigt nur die Zeile zu seiner Notiz', async () => {
    await import('../editor/Editor');
    const [id, other] = [await note(api, [p('a')], 'Zelten'), await note(api, [p('a')], 'Andere')];
    api.testing.foreignPurge(doc(other), { device: 'Laptop' }); // schon vor dem Öffnen offen
    render(<DocWindow api={noteWindowApi(api)} id={id} onClose={() => {}} />);
    await pass(200);
    expect([line(), notice()]).toEqual(['', '']);
    await purge(doc(other));
    await pass(200);
    expect([line(), notice()]).toEqual(['', '']);
    await purge(doc(id));
    await pass(200);
    expect([line(), notice()]).toEqual(['Behalten oder löschen?|Ansehen', '']);
    await act(async () => api.testing.decidedThere(id, true));
    await pass(200);
    expect(line()).toBe('');
  });

  it('im Notizfenster steht auch eine Frage da, die schon offen war, und lässt sich beantworten', async () => {
    await import('../editor/Editor');
    const id = await note(api, [p('a')], 'Zelten');
    api.testing.foreignPurge(doc(id), { device: 'Laptop' });
    render(<DocWindow api={noteWindowApi(api)} id={id} onClose={() => {}} />);
    await pass(200);
    expect(line()).toBe('Behalten oder löschen?|Ansehen');
    await click(/^Ansehen/);
    await click('Behalten', dialog()!);
    expect([dialog(), line(), await api.syncQuestions()]).toEqual([null, '', []]);
  });

  it('ließ sie sich im Notizfenster beim Öffnen nicht lesen, kommt sie beim nächsten Anlass', async () => {
    await import('../editor/Editor');
    const id = await note(api, [p('a')], 'Zelten');
    api.testing.foreignPurge(doc(id), { device: 'Laptop' });
    const view = noteWindowApi(api);
    const ask = vi.spyOn(view, 'syncQuestions').mockRejectedValueOnce(new Error('gesperrt'));
    render(<DocWindow api={view} id={id} onClose={() => {}} />);
    await pass(200);
    expect([ask.mock.calls.length, line()]).toEqual([1, '']);
    await act(async () => api.emit('sync-changed'));
    await pass(200);
    expect(line()).not.toBe('');
  });

  it('ließ sich die Liste nicht lesen, meldet sich die neue Frage beim nächsten Anlass', async () => {
    const id = await note(api, [p('a')], 'Zelten');
    await open();
    const ask = vi.spyOn(api, 'syncQuestions').mockRejectedValue(new Error('gesperrt'));
    await purge(doc(id));
    await pass(200);
    expect(notice()).toBe('');
    ask.mockRestore();
    await act(async () => api.emit('sync-changed'));
    await pass(200);
    expect(notice()).toContain('Zelten');
  });

  it('dort beantwortet: Frage weg, die Meldung sagt das Ergebnis', async () => {
    const [a, b] = [await note(api, [p('a')], 'Zelten'), await note(api, [p('a')], 'Kochen')];
    await open();
    await purge(doc(a));
    await purge(doc(b));
    await pass(200);
    await act(async () => api.testing.decidedThere(a, true));
    await pass(200);
    expect(notice()).toMatch(/^Behalten: „Zelten“\. „Kochen“ wurde auf Laptop endgültig gelöscht\. Unabhängig davon wurde hier etwas geändert\.Ansehen×$/);
    await act(async () => api.testing.decidedThere(b, false));
    await pass(200);
    expect(notice()).toMatch(/^Endgültig gelöscht: „Kochen“\.×$/);
  });

  it('kommt mit einem Ergebnis eine neue Frage, steht beides da', async () => {
    const [a, b] = [await note(api, [p('a')], 'Zelten'), await note(api, [p('a')], 'Kochen')];
    api.testing.foreignPurge(doc(a), { device: 'Laptop' });
    await open();
    await act(async () => {
      api.testing.decidedThere(a, true);
      api.testing.foreignPurge(doc(b), { device: 'Laptop' });
    });
    await pass(200);
    expect(notice()).toMatch(/^Behalten: „Zelten“\. „Kochen“ wurde auf Laptop .*Ansehen×$/);
  });

  it('„Behalten“ geht von selbst, „Endgültig gelöscht“ und eine offene Frage bleiben', async () => {
    const ids = [await note(api, [p('a')], 'Zelten'), await note(api, [p('a')], 'Kochen')];
    await open();
    for (const id of ids) await purge(doc(id));
    await pass(200);
    await act(async () => api.testing.decidedThere(ids[0], true));
    await pass(30_000);
    expect(notice()).toMatch(/^Behalten: „Zelten“\. „Kochen“ wurde auf Laptop/);
    await act(async () => api.testing.decidedThere(ids[1], true));
    await pass(5000);
    expect(notice()).toMatch(/^Behalten: „Kochen“\.×$/);
    await pass(4000);
    expect(notice()).toBe('');
    await purge(doc(ids[0]));
    await act(async () => api.testing.decidedThere(ids[0], false));
    await pass(30_000);
    expect(notice()).toMatch(/^Endgültig gelöscht: „Zelten“\.×$/);
  });

  it('„Das ist schon entschieden.“ bleibt nicht über einer anderen Notiz stehen, ein anderer Fehler schon', async () => {
    const id = await note(api, [p('a')], 'Zelten');
    await note(api, [p('a')], 'Kochen');
    api.testing.foreignPurge(doc(id), { device: 'Laptop' });
    await open();
    await openInApp('Zelten');
    await click(/^Ansehen/);
    await act(async () => api.testing.decidedThere(id, true));
    await pass(200);
    await click('Behalten', dialog()!);
    const error = () => document.querySelector('.wl-error span')?.textContent ?? '';
    expect(error()).toBe('Das ist schon entschieden.');
    await click('Timeline');
    expect(error()).toBe('');
    vi.spyOn(api, 'createDocument').mockRejectedValueOnce(new Error('voll'));
    await click(/Neu$/);
    expect(error()).toContain('voll');
    await openInApp('Kochen');
    expect(error()).toContain('voll');
  });

  it('kommt nach „Das ist schon entschieden.“ ein anderer Fehler, bleibt der beim Wechsel der Ansicht stehen', async () => {
    const id = await note(api, [p('a')], 'Zelten');
    api.testing.foreignPurge(doc(id), { device: 'Laptop' });
    await open();
    await openInApp('Zelten');
    await click(/^Ansehen/);
    await act(async () => api.testing.decidedThere(id, true));
    await pass(200);
    await click('Behalten', dialog()!);
    const error = () => document.querySelector('.wl-error span')?.textContent ?? '';
    expect(error()).toBe('Das ist schon entschieden.');
    vi.spyOn(api, 'createDocument').mockRejectedValueOnce(new Error('voll'));
    await click(/Neu$/);
    expect(error()).toContain('voll');
    await click('Timeline');
    expect(error()).toContain('voll');
  });

  it('weggeklickt, kommt die Erinnerung mit dem nächsten Ergebnis nicht wieder', async () => {
    const [a, b] = [await note(api, [p('a')], 'Zelten'), await note(api, [p('a')], 'Kochen')];
    await open();
    await purge(doc(a));
    await purge(doc(b));
    await pass(200);
    await click('Hinweis schließen');
    await act(async () => api.testing.decidedThere(a, true));
    await pass(200);
    expect(notice()).toMatch(/^Behalten: „Zelten“\.×$/);
  });

  it('eine ältere Liste, die später ankommt, meldet kein falsches Ergebnis', async () => {
    const [a, b] = [await note(api, [p('a')], 'Zelten'), await note(api, [p('a')], 'Kochen')];
    api.testing.foreignPurge(doc(a), { device: 'Laptop' });
    await open();
    const ask = api.syncQuestions;
    const old = await ask();
    let late = () => {};
    api.syncQuestions = () => new Promise((yes) => (late = () => yes(old)));
    await act(async () => api.emit('sync-changed'));
    api.syncQuestions = ask;
    await purge(doc(b));
    await pass(200);
    await act(async () => late());
    await pass(200);
    expect(notice()).toMatch(/^2 Notizen oder Personen/);
  });

  it('die eigene Antwort scheiterte, dort wurde anders entschieden: Es zählt, was gilt', async () => {
    const id = await note(api, [p('a')], 'Zelten');
    api.testing.foreignPurge(doc(id), { device: 'Laptop' });
    await open();
    await go('Sync');
    vi.spyOn(api, 'syncAnswerQuestion').mockRejectedValueOnce(new Error('voll'));
    await click('Behalten');
    await act(async () => api.testing.decidedThere(id, false));
    await pass(200);
    expect(notice()).toMatch(/^Endgültig gelöscht: „Zelten“\./);
  });

  it('auch für die rechte Notiz gilt: dort gelöscht, nur ihr eigener Hinweis', async () => {
    const [left, right] = [await note(api, [p('a')], 'Links'), await note(api, [p('a')], 'Rechts')];
    void left;
    api.testing.foreignPurge(doc(right), { device: 'Laptop' });
    await open();
    await openInApp('Links');
    fireEvent.click(document.querySelector<HTMLElement>('.wl-sidebar')!.querySelectorAll<HTMLElement>('.wl-card__head')[0], { ctrlKey: true });
    await pass(500);
    expect(document.querySelector('.wl-docwrap--side')).not.toBeNull();
    await act(async () => api.testing.decidedThere(right, false));
    await pass(2000);
    expect(screen.getByText(/Dokument wurde endgültig gelöscht/)).toBeInTheDocument();
    expect(notice()).toBe('');
  });

  it('mehrere zugleich beantwortet: beides in einer Meldung', async () => {
    const ids = [await note(api, [p('a')], 'Eins'), await note(api, [p('a')], 'Zwei'), await note(api, [p('a')], 'Drei')];
    for (const id of ids) api.testing.foreignPurge(doc(id), { device: 'Laptop' });
    await open();
    await act(async () => {
      api.testing.decidedThere(ids[0], true);
      api.testing.decidedThere(ids[1], false);
      api.testing.decidedThere(ids[2], true);
    });
    await pass(200);
    expect(notice()).toMatch(/^Behalten: „Eins“, „Drei“\. Endgültig gelöscht: „Zwei“\./);
  });

  it('das Ergebnis auch auf Englisch, mit den Anführungszeichen dort', async () => {
    setLang('en');
    const ids = [await note(api, [p('a')], 'One'), await note(api, [p('a')], '')];
    for (const id of ids) api.testing.foreignPurge(doc(id), { device: 'Laptop' });
    await open();
    await act(async () => ids.forEach((id) => api.testing.decidedThere(id, true)));
    await pass(200);
    expect(notice()).toMatch(/^Kept: “One”, “Untitled note”\./);
  });

  it('eine andere Bibliothek: Verschwundene Fragen sind nicht beantwortet', async () => {
    const id = await note(api, [p('a')], 'Zelten');
    api.testing.foreignPurge(doc(id), { device: 'Laptop' });
    await open({ generation: 1 });
    api.libraryGeneration = async () => 1;
    await act(async () => {
      api.putSync(syncStatus({ generation: 2 }));
      await Promise.resolve();
      api.testing.decidedThere(id, false);
    });
    await pass(500);
    expect(screen.getByText(/Bibliothek/)).toBeInTheDocument();
    expect(notice()).toBe('');
  });

  it('die Palette führt zu offenen Löschfragen, und nur dann', async () => {
    const id = await note(api, [p('a')], 'Zelten');
    await open();
    const entry = async () => {
      fireEvent.keyDown(document.body, { key: 'k', ctrlKey: true });
      await pass(200);
      return screen.queryByText('Gelöscht oder behalten: ansehen');
    };
    expect(await entry()).toBeNull();
    fireEvent.keyDown(document.body, { key: 'k', ctrlKey: true });
    await purge(doc(id));
    await pass(200);
    fireEvent.click((await entry())!);
    await pass(200);
    expect(cards()).toHaveLength(1);
  });

  it('war es hier nicht zu sehen und ist es noch nicht da, behauptet sie nichts', async () => {
    const id = await note(api, [p('a')], 'Zelten');
    api.testing.foreignPurge(doc(id), { device: null, editedBy: ['Laptop'], presentHere: false });
    await open();
    await act(async () => api.testing.decidedThere(id, false));
    await pass(200);
    expect(notice()).toMatch(/^Auf einem anderen Gerät entschieden: eine Notiz\. Wurde „Behalten“ gewählt, kommt der Inhalt noch hier an\./);
  });

  it('hier beantwortet: auch dann das Ergebnis, selbst wenn es noch nicht übertragen ist', async () => {
    const id = await note(api, [p('a')], 'Zelten');
    api.testing.foreignPurge(doc(id), { device: null, editedBy: ['Laptop'], presentHere: false });
    await open();
    await go('Sync');
    const get = api.getDocument;
    api.getDocument = async (x, o) => (x === id ? Promise.reject(new Error('Nicht gefunden: Dokument')) : get(x, o));
    await click('Behalten');
    expect(notice()).toMatch(/^Behalten: eine Notiz\./);
  });

  it('mehrere ohne Titel: Das Ergebnis zählt sie', async () => {
    const ids: string[] = [];
    for (const title of ['Eins', 'Zwei', 'Drei']) ids.push(await note(api, [p('a')], title));
    api.testing.foreignPurge(doc(ids[0]), { device: 'Laptop' });
    for (const id of ids.slice(1)) api.testing.foreignPurge(doc(id), { device: null, editedBy: ['Laptop'], presentHere: false });
    await open();
    await act(async () => ids.forEach((id) => api.testing.decidedThere(id, true)));
    await pass(200);
    expect(notice()).toMatch(/^Behalten: „Eins“, 2 Notizen\./);
  });

  it('dort gelöscht, während sie hier offen ist: nur der Hinweis in der Notiz', async () => {
    const id = await note(api, [p('a')], 'Zelten');
    await open();
    await openInApp('Zelten');
    await purge(doc(id));
    await pass(200);
    expect(notice()).toContain('Zelten');
    await act(async () => api.testing.decidedThere(id, false));
    await pass(2000);
    expect(screen.getByText(/Dokument wurde endgültig gelöscht/)).toBeInTheDocument();
    expect(notice()).toBe('');
  });
});

describe('„… liegt jetzt im Papierkorb. Rückgängig“ geht, sobald es nicht mehr stimmt', () => {
  const trashed = async (kind: 'document' | 'person') => {
    const id = kind === 'person' ? await newPerson() : await note(api, [p('a')], 'Zelten');
    await open();
    if (kind === 'person') await openPersonInApp();
    else {
      await openInApp('Zelten');
      await click('Weitere Aktionen für dieses Dokument');
    }
    if (kind === 'person') await click('Löschen');
    else fireEvent.click(screen.getByRole('menuitem', { name: 'In den Papierkorb' }));
    await pass(300);
    expect(notice()).toMatch(/liegt jetzt im Papierkorb\.Rückgängig/);
    return { kind, id } as SyncObject;
  };
  const openPersonInApp = async () => {
    await click('Personen');
    await click(/Anna Berger/);
  };

  it.each(['document', 'person'] as const)('%s: anderswo endgültig gelöscht', async (kind) => {
    const { id } = await trashed(kind);
    await act(async () => {
      await (kind === 'person' ? api.purgePerson(id) : api.purge(id));
      api.emit('documents-changed', kind === 'person' ? '' : id);
    });
    await pass(100);
    expect(notice()).toBe('');
  });

  it.each(['document', 'person'] as const)('%s: im Papierkorb hier wiederhergestellt', async (kind) => {
    await trashed(kind);
    await go('Papierkorb');
    expect(notice()).toMatch(/liegt jetzt im Papierkorb/);
    await click('Wiederherstellen');
    expect(notice()).toBe('');
  });

  it.each(['document', 'person'] as const)('%s: über „Zurück“ geöffnet und dort wiederhergestellt', async (kind) => {
    await trashed(kind);
    fireEvent.keyDown(window, { key: '[', ctrlKey: true });
    await pass(500);
    await click('Wiederherstellen');
    expect(notice()).toBe('');
  });

  it.each(['document', 'person'] as const)('%s: auf dem anderen Gerät geändert: nur noch die Meldung, dass es zurück ist', async (kind) => {
    const { id } = await trashed(kind);
    const ask = kind === 'person' ? 'getPerson' : 'getDocument';
    vi.spyOn(api, ask).mockRejectedValue(new Error('gesperrt')); // nachsehen geht gerade nicht
    await act(async () => (kind === 'person' ? api.testing.foreignPerson(id, { company: 'Dort' }, 'Laptop') : api.testing.foreignEdit(id, [p('a', 'dort')], 'Laptop')));
    await pass(100);
    expect(document.body).toHaveTextContent(/ist aus dem Papierkorb zurück/);
    expect(document.body).not.toHaveTextContent(/liegt jetzt im Papierkorb/);
  });

  it('eine andere Notiz geändert, oder nachsehen geht nicht: Sie bleibt', async () => {
    const other = await note(api, [p('x')], 'Kochen');
    await trashed('document');
    await act(async () => api.testing.foreignEdit(other, [p('x', 'dort')], 'Laptop'));
    await pass(100);
    vi.spyOn(api, 'getDocument').mockRejectedValue(new Error('gesperrt'));
    await act(async () => api.emit('documents-changed'));
    await pass(100);
    expect(notice()).toMatch(/liegt jetzt im Papierkorb/);
  });
});

describe('Kein Aufwand ohne Frage', () => {
  it('nachgesehen wird nie, auch nicht beim Öffnen, Tippen, Speichern oder bei neuem Zustand', async () => {
    const id = await note(api, [p('a')], 'Zelten');
    const asked = vi.spyOn(api, 'syncQuestions');
    await open();
    await openInApp('Zelten');
    editorIn().cursor('a');
    editorIn().type('x');
    await pass(3000);
    await act(async () => api.emit('sync-changed'));
    await act(async () => api.testing.foreignEdit(id, [p('a', 'dort')], 'Mac'));
    await pass(3000);
    expect(asked).not.toHaveBeenCalled();
    expect(document.querySelector('.wl-conflicts, .wl-questions')).toBeNull();
  });

  it('das Notizfenster kennt den Zustand nicht: einmal beim Öffnen, danach nicht mehr', async () => {
    await import('../editor/Editor');
    const id = await note(api, [p('a')], 'Zelten');
    const asked = vi.spyOn(api, 'syncQuestions');
    const view = noteWindowApi(api);
    const status = vi.spyOn(view, 'syncStatus');
    render(<DocWindow api={view} id={id} onClose={() => {}} />);
    await pass(500);
    for (let i = 0; i < 3; i++) {
      editorIn().cursor('a');
      editorIn().type('x');
      await pass(3000);
      await act(async () => api.emit('sync-changed'));
    }
    await act(async () => api.testing.foreignEdit(id, [p('a', 'dort')], 'Mac'));
    await pass(3000);
    expect(asked).toHaveBeenCalledTimes(1);
    expect(status).not.toHaveBeenCalled();
  });

  it('ohne Abgleich bleibt alles weg', async () => {
    const id = await note(api, [p('a')], 'Zelten');
    api.testing.foreignPurge(doc(id), { device: 'Laptop' });
    await open({ available: false });
    await openInApp('Zelten');
    expect([line(), notice()]).toEqual(['', '']);
  });
});
