// Konflikte und Löschfragen in der In-Memory-API: dieselben Regeln wie `sync::review` im Kern, denn die Oberfläche
// wird dagegen getestet.
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { completePerson, personData } from '../lib/people';
import { syncStatus } from '../test/sync';
import { createMemoryApi } from './memory';
import type { BlockJson, SyncNotice } from './types';

const task = (id: string, text: string, checked = false): BlockJson => ({ id, type: 'checkListItem', props: { checked }, content: [{ type: 'text', text, styles: {} }], children: [] });
const TEXT = 'Hier hat sich inzwischen etwas geändert. Bitte noch einmal ansehen.';
const LATE = 'Das ist schon entschieden.';

let api: ReturnType<typeof createMemoryApi>;
let id: string;
beforeEach(async () => {
  let now = 1_000_000;
  api = createMemoryApi(() => ++now);
  id = (await api.createDocument('Europe/Berlin')).id;
  await api.setTitle(id, 'Einkauf');
  await api.saveDocument(id, [task('a', 'eins'), task('b', 'zwei')]);
});
const blocks = async () => (await api.getDocument(id)).blocks;
const only = async () => {
  const views = await api.syncConflicts(id);
  expect(views).toHaveLength(1);
  return views[0];
};

/** `a` wurde auf „Laptop“ zu `there` und hier, ohne es zu kennen, zu `here`. */
async function textConflict(there = task('a', 'dort'), here = task('a', 'hier')) {
  const { heads, blocks: before } = await api.getDocument(id);
  api.testing.foreignEdit(id, [there, before[1]], 'Laptop');
  await api.saveDocument(id, [here, before[1]], { meta: heads.meta, edited: [{ id: 'a', heads: heads.blocks.a, before: before[0] }], removed: [], structure: null });
}

describe('Konflikte', () => {
  it('ohne Konflikt: nichts', async () => {
    api.testing.foreignEdit(id, [task('a', 'dort'), task('b', 'zwei')]);
    expect(await api.syncConflicts()).toEqual([]);
  });

  it('jede Seite ist, was ihre Wahl ergibt: der ganze Block, dazu, was sich unterscheidet', async () => {
    await textConflict(task('a', 'dort', true));
    const v = await only();
    expect(v).toMatchObject({ title: 'Einkauf', fields: ['content'], conflict: { objectKind: 'block', objectId: id, target: 'a', kind: 'edit' } });
    // Der Haken von dort gilt schon und steht deshalb auf beiden Seiten.
    expect(v.sides.map((s) => [s.device, s.current, s.block, s.text])).toEqual([
      [null, true, task('a', 'hier', true), null],
      ['Laptop', false, task('a', 'dort', true), null],
    ]);
    await api.syncResolveConflict(v, v.sides[1].uid);
    expect(await blocks()).toEqual([task('a', 'dort', true), task('b', 'zwei')]);
    expect(await api.syncConflicts()).toEqual([]);
  });

  describe('Art und Inhalt passen nicht zusammen', () => {
    const text = (s: string) => [{ type: 'text', text: s, styles: {} }];
    const table: BlockJson = { id: 'a', type: 'table', props: {}, content: { type: 'tableContent', rows: [{ cells: [text('Zelle')] }] }, children: [] };
    const para = (s: string): BlockJson => ({ id: 'a', type: 'paragraph', props: {}, content: text(s), children: [] });

    it('beide Fassungen stehen ganz zur Wahl, auch wenn hier nur der Text geändert wurde', async () => {
      await textConflict(table, task('a', 'hier'));
      const v = await only();
      expect(v.sides.map((s) => s.block)).toEqual([task('a', 'hier'), table]);
      await api.syncResolveConflict(v, v.sides[1].uid);
      expect((await blocks())[0]).toEqual(table);
      expect(await api.syncConflicts()).toEqual([]);
    });

    it('wird der Block danach zur Tabelle, bleibt die andere Fassung, wie sie war', async () => {
      await textConflict(para('dort'), para('hier'));
      await api.saveDocument(id, [table, (await blocks())[1]]);
      const v = await only();
      expect(v.sides.map((s) => s.block)).toEqual([table, para('dort')]);
      await api.syncResolveConflict(v, v.sides[1].uid);
      expect((await blocks())[0]).toEqual(para('dort'));
    });

    it('passt der Text in die neue Art, gilt beides, ohne Konflikt', async () => {
      await textConflict({ ...task('a', 'eins'), type: 'heading', props: { level: 2 } }, task('a', 'hier'));
      expect((await blocks())[0]).toEqual({ ...para('hier'), type: 'heading', props: { level: 2 } });
      expect(await api.syncConflicts()).toEqual([]);
    });
  });

  it('nur Farbe oder Haken verschieden: `fields` nennt es', async () => {
    const red = (color: string) => ({ ...task('a', 'eins'), props: { checked: false, color } });
    await textConflict(red('red'), red('blue'));
    expect((await only()).fields).toEqual(['props.color']);
  });

  it('bearbeitet gegen gelöscht', async () => {
    const { heads, blocks: before } = await api.getDocument(id);
    api.testing.foreignEdit(id, [before[1]], 'Laptop');
    const save = { meta: heads.meta, edited: [{ id: 'a', heads: heads.blocks.a, before: before[0] }], removed: [], structure: null };
    await api.saveDocument(id, [task('a', 'hier'), before[1]], save);
    const v = await only();
    expect([v.conflict.kind, v.fields]).toEqual(['deleted', []]);
    expect(v.sides.map((s) => [s.device, s.block])).toEqual([[null, task('a', 'hier')], ['Laptop', null]]);
    await api.syncResolveConflict(v, v.sides[1].uid);
    expect((await blocks()).map((b) => b.id)).toEqual(['b']);
  });

  it('Titel und Personenfeld als Text, Listen mit einer Zeile je Eintrag', async () => {
    const { heads } = await api.getDocument(id);
    api.testing.foreignTitle(id, 'Dort', 'Laptop');
    await api.setTitle(id, 'Hier', { before: 'Einkauf', heads: heads.meta });
    const title = await only();
    expect([title.conflict.objectKind, title.fields, title.sides.map((s) => s.text)]).toEqual(['document', ['title'], ['Hier', 'Dort']]);
    await api.syncResolveConflict(title, title.sides[1].uid);
    expect((await api.getDocument(id)).title).toBe('Dort');

    const person = await api.createPerson(completePerson({ firstName: 'Anna' }));
    const shown = await api.getPerson(person.id);
    const phones = ['1', '2'].map((value) => ({ label: 'Mobil', value }));
    api.testing.foreignPerson(person.id, { phones }, 'Laptop');
    await api.updatePerson(person.id, { ...personData(shown), phones: [{ label: '', value: '3' }] }, { before: personData(shown), heads: shown.heads });
    const [v] = await api.syncConflicts(person.id);
    expect([v.title, v.conflict.objectKind, v.conflict.target, v.sides.map((s) => s.text)]).toEqual(['Anna', 'person', 'phones', ['3', 'Mobil: 1\nMobil: 2']]);
    await api.syncResolveConflict(v, v.sides[1].uid);
    expect((await api.getPerson(person.id)).phones).toEqual(phones);
  });

  it('nichts gewählt, was nicht zu sehen war; eine zweite Antwort kommt zu spät', async () => {
    await textConflict();
    const old = await only();
    api.testing.foreignEdit(id, [task('a', 'hier', true), task('b', 'zwei')], 'Laptop');
    await expect(api.syncResolveConflict(old, old.sides[1].uid)).rejects.toMatchObject({ kind: 'settled', message: TEXT });
    expect((await blocks())[0]).toEqual(task('a', 'hier', true));
    const now = await only();
    await expect(api.syncResolveConflict(now, 'fremd')).rejects.toMatchObject({ kind: 'other' });
    await api.syncResolveConflict(now, now.sides[0].uid);
    await expect(api.syncResolveConflict(now, now.sides[1].uid)).rejects.toMatchObject({ kind: 'settled', message: LATE });
    expect((await blocks())[0]).toEqual(task('a', 'hier', true));
  });

  it('auch die gezeigte Seite nennt, wer sie schrieb', async () => {
    const { heads } = await api.getDocument(id);
    await textConflict();
    api.testing.foreignEdit(id, [task('a', 'dort weiter'), task('b', 'zwei')], 'Mac');
    expect((await only()).sides.map((s) => s.device)).toEqual(['Mac', 'Laptop']);
    api.testing.decidedThere(id);
    api.testing.foreignTitle(id, 'Dort', 'Laptop');
    await api.setTitle(id, 'Hier', { before: 'Einkauf', heads: heads.meta });
    expect((await only()).sides.map((s) => s.device)).toEqual([null, 'Laptop']);
    api.testing.foreignTitle(id, 'Dort weiter', 'Mac');
    expect((await only()).sides.map((s) => s.device)).toEqual(['Mac', 'Laptop']);

    const { id: person } = await api.createPerson(completePerson({ firstName: 'Anna' }));
    const shown = await api.getPerson(person);
    api.testing.foreignPerson(person, { company: 'Dort' }, 'Laptop');
    await api.updatePerson(person, { ...personData(shown), company: 'Hier' }, { before: personData(shown), heads: shown.heads });
    api.testing.foreignPerson(person, { company: 'Dort weiter' }, 'Mac');
    expect((await api.syncConflicts(person))[0].sides.map((s) => s.device)).toEqual(['Mac', 'Laptop']);
  });

  // Beobachtet am Kern: Ein Gerät steht für die ganze Fassung, nicht für das strittige Feld.
  const devices = (v: { sides: { device: string | null }[] }) => v.sides.map((x) => x.device);

  it('wer den Block sonst ändert, steht an der gezeigten Seite, auch wenn der Text von dort ist', async () => {
    await textConflict();
    api.testing.foreignEdit(id, [task('a', 'hier', true), task('b', 'zwei')], 'Laptop');
    expect([(await only()).fields, devices(await only())]).toEqual([['content'], ['Laptop', 'Laptop']]);
    await api.saveDocument(id, [task('a', 'hier'), task('b', 'zwei')]);
    expect(devices(await only())).toEqual([null, 'Laptop']);
  });

  it('nach „Behalten“ stehen beide Texte als Fassungen dieses Geräts zur Wahl', async () => {
    const { heads, blocks: before } = await api.getDocument(id);
    api.testing.foreignEdit(id, [before[1]], 'Mac');
    await api.saveDocument(id, before, { meta: heads.meta, edited: [{ id: 'a', heads: heads.blocks.a, before: task('a', 'null') }], removed: [], structure: null });
    await textConflict();
    api.testing.foreignEdit(id, [task('a', 'hier', true), before[1]], 'Laptop');
    const v = await only();
    expect([v.conflict.kind, devices(v), devices({ sides: v.more })]).toEqual(['deleted', ['Laptop', 'Mac'], ['Laptop']]);
    await api.syncResolveConflict(v, v.sides[0].uid);
    const left = await only();
    expect([left.conflict.kind, left.fields, devices(left)]).toEqual(['edit', ['content'], [null, null]]);
    expect(left.sides[1].at).toBeGreaterThan(v.sides[1].at);
  });

  it('Personen: Ein anderes Feld und die Wahl eines Felds ändern, wer an einer Seite steht', async () => {
    const both = async (): Promise<string> => {
      const { id: person } = await api.createPerson(completePerson({ firstName: 'Anna' }));
      const shown = await api.getPerson(person);
      api.testing.foreignPerson(person, { company: 'cB', note: 'nB' }, 'Laptop');
      await api.updatePerson(person, { ...personData(shown), company: 'cA', note: 'nA' }, { before: personData(shown), heads: shown.heads });
      return person;
    };
    for (const side of [0, 1]) {
      const person = await both();
      const views = () => api.syncConflicts(person);
      expect((await views()).map(devices)).toEqual([[null, 'Laptop'], [null, 'Laptop']]);
      api.testing.foreignPerson(person, { firstName: 'Anne' }, 'Laptop');
      expect((await views()).map(devices)).toEqual([['Laptop', 'Laptop'], ['Laptop', 'Laptop']]);
      const note = (await views()).find((v) => v.conflict.target === 'note')!;
      await api.syncResolveConflict(note, note.sides[side].uid);
      // Neu geschrieben wird nur die Fassung, in der noch der andere Wert stand.
      expect((await views()).map(devices)).toEqual([side === 0 ? ['Laptop', null] : [null, 'Laptop']]);
    }
  });

  it('im Papierkorb steht nichts zur Wahl, und die alte Ansicht holt nichts heraus', async () => {
    api.putSync(syncStatus());
    await textConflict();
    const old = await only();
    await api.trash(id);
    expect([await api.syncConflicts(), await api.syncConflicts(id), (await api.syncStatus())!.openConflicts]).toEqual([[], [], 0]);
    for (const { uid } of old.sides) await expect(api.syncResolveConflict(old, uid)).rejects.toMatchObject({ kind: 'settled', message: TEXT });
    expect((await api.getDocument(id)).deletedAt).not.toBeNull();
    await api.restore(id);
    expect((await api.syncStatus())!.openConflicts).toBe(1);
    const again = await only();
    await api.syncResolveConflict(again, again.sides[1].uid);
    expect((await blocks())[0]).toEqual(task('a', 'dort'));

    const { id: person } = await api.createPerson(completePerson({ firstName: 'Anna' }));
    const shown = await api.getPerson(person);
    api.testing.foreignPerson(person, { company: 'Dort' });
    await api.updatePerson(person, { ...personData(shown), company: 'Hier' }, { before: personData(shown), heads: shown.heads });
    const [v] = await api.syncConflicts(person);
    await api.trashPerson(person);
    expect(await api.syncConflicts()).toEqual([]);
    await expect(api.syncResolveConflict(v, v.sides[1].uid)).rejects.toMatchObject({ kind: 'settled', message: TEXT });
    expect((await api.getPerson(person)).company).toBe('Hier');
    await api.restorePerson(person);
    expect(await api.syncConflicts()).toHaveLength(1);
  });

  it('dort entschieden', async () => {
    await textConflict();
    const v = await only();
    api.testing.decidedThere(id);
    expect(await api.syncConflicts()).toEqual([]);
    await expect(api.syncResolveConflict(v, v.sides[1].uid)).rejects.toMatchObject({ kind: 'settled', message: LATE });
  });

  it('meldet die Wahl und zählt mit', async () => {
    api.putSync(syncStatus());
    await textConflict();
    expect((await api.syncStatus())!.openConflicts).toBe(1);
    const [documents, sync] = [vi.fn(), vi.fn()];
    api.onDocumentsChanged(documents);
    api.onSyncChanged(sync);
    const v = await only();
    await api.syncResolveConflict(v, v.sides[0].uid);
    expect(documents.mock.calls).toEqual([[id]]);
    expect(sync).toHaveBeenCalledTimes(1);
    expect((await api.syncStatus())!.openConflicts).toBe(0);
  });
});

it('Papierkorb: hinein und heraus meldet, dass sich die Zahl geändert hat', async () => {
  const { id: person } = await api.createPerson(completePerson({ firstName: 'Anna' }));
  const sync = vi.fn();
  api.onSyncChanged(sync);
  await api.trash(id);
  expect(sync).toHaveBeenCalledTimes(1);
  await api.restore(id);
  expect(sync).toHaveBeenCalledTimes(2);
  await api.trashPerson(person);
  await api.restorePerson(person);
  expect(sync).toHaveBeenCalledTimes(4);
  // Speichern meldet nichts.
  await api.saveDocument(id, [task('a', 'eins!'), task('b', 'zwei')]);
  expect(sync).toHaveBeenCalledTimes(4);
});

describe('Löschfragen', () => {
  it('kommt einmal als Meldung und steht in der Liste', async () => {
    const seen: SyncNotice[] = [];
    api.onSyncNotice((n) => seen.push(n));
    const target = { kind: 'document', id } as const;
    api.testing.foreignPurge(target, { device: 'Laptop', editedBy: ['Mac', null] });
    expect(seen).toEqual([{ kind: 'question', object: target, title: 'Einkauf', device: 'Laptop' }]);
    const [q] = await api.syncQuestions();
    expect(q).toMatchObject({ deletedBy: 'Laptop', editedBy: [null, 'Mac'], question: { target, title: 'Einkauf', presentHere: true } });
  });

  it('löscht nur, was zu sehen war; behalten geht trotzdem', async () => {
    api.testing.foreignPurge({ kind: 'document', id });
    const [q] = await api.syncQuestions();
    await api.saveDocument(id, [task('a', 'noch etwas')]);
    await expect(api.syncAnswerQuestion(q, false)).rejects.toMatchObject({ kind: 'settled', message: TEXT });
    expect(await blocks()).toEqual([task('a', 'noch etwas')]);
    await api.syncAnswerQuestion(q, true);
    expect(await api.syncQuestions()).toEqual([]);
    await expect(api.syncAnswerQuestion(q, false)).rejects.toMatchObject({ kind: 'settled', message: LATE });
    expect(await blocks()).toHaveLength(1);
  });

  it('eine neue Löschung ist eine neue Frage', async () => {
    api.testing.foreignPurge({ kind: 'document', id });
    const [q] = await api.syncQuestions();
    api.testing.foreignPurge({ kind: 'document', id });
    await expect(api.syncAnswerQuestion(q, true)).rejects.toMatchObject({ kind: 'settled', message: LATE });
    expect(await api.syncQuestions()).toHaveLength(1);
  });

  it('hier nicht zu sehen: „Behalten“ bringt es, „Löschen“ nicht', async () => {
    const other = (await api.createPerson(completePerson({ firstName: 'Anna' }))).id;
    for (const target of [{ kind: 'document', id }, { kind: 'person', id: other }] as const) api.testing.foreignPurge(target, { presentHere: false });
    await expect(api.getDocument(id)).rejects.toThrow(/Nicht gefunden/);
    const questions = await api.syncQuestions();
    expect(questions.map((q) => [q.question.title, q.question.presentHere])).toEqual([['Einkauf', false], ['Anna', false]]);
    await api.syncAnswerQuestion(questions[0], true);
    await api.syncAnswerQuestion(questions[1], false);
    expect((await api.getDocument(id)).title).toBe('Einkauf');
    await expect(api.getPerson(other)).rejects.toThrow(/Nicht gefunden/);
  });
});

it('dort beantwortet: „Behalten“ bringt auch zurück, was hier nicht zu sehen war; „Löschen“ nimmt es weg', async () => {
  const target = { kind: 'document', id } as const;
  api.testing.foreignPurge(target, { device: null, editedBy: ['Laptop'], presentHere: false });
  // Wer endgültig gelöscht hat, kennt den Titel nicht mehr.
  expect(await api.syncQuestions()).toMatchObject([{ deletedBy: null, editedBy: ['Laptop'], question: { title: '' } }]);
  api.testing.decidedThere(id, true);
  expect([(await api.getDocument(id)).title, await api.syncQuestions()]).toEqual(['Einkauf', []]);
  api.testing.foreignPurge(target);
  api.testing.decidedThere(id, false);
  await expect(api.getDocument(id)).rejects.toThrow(/Nicht gefunden/);
});

it('ohne Abgleich bleiben die Listen leer, und nichts lässt sich beantworten', async () => {
  await textConflict();
  api.testing.foreignPurge({ kind: 'document', id });
  const [[v], [q]] = [await api.syncConflicts(), await api.syncQuestions()];
  api.putSync(syncStatus({ available: false }));
  expect([await api.syncConflicts(), await api.syncQuestions()]).toEqual([[], []]);
  await expect(api.syncResolveConflict(v, v.sides[1].uid)).rejects.toMatchObject({ kind: 'not_available' });
  await expect(api.syncAnswerQuestion(q, false)).rejects.toMatchObject({ kind: 'not_available' });
  expect((await blocks())[0]).toEqual(task('a', 'hier'));
});

it('eine Bearbeitung von dort holt aus dem Papierkorb und wird gemeldet; ein Anhang kommt an', async () => {
  const [seen, files] = [vi.fn(), vi.fn()];
  const off = api.onSyncNotice(seen);
  api.onAttachmentArrived(files);
  await api.trash(id);
  api.testing.foreignEdit(id, [task('a', 'dort')], 'Laptop');
  expect((await api.getDocument(id)).deletedAt).toBeNull();
  expect(seen.mock.calls).toEqual([[{ kind: 'restoredFromTrash', object: { kind: 'document', id }, title: 'Einkauf', device: 'Laptop' }]]);
  off();
  await api.trash(id);
  api.testing.foreignEdit(id, [task('a', 'dort 2')]);
  expect(seen).toHaveBeenCalledTimes(1);
  api.testing.attachmentArrived('abc');
  expect(files.mock.calls).toEqual([['abc']]);
});

it('nennt das Gerät des Übernommenen, nicht das der letzten Änderung', async () => {
  const { heads } = await api.getDocument(id);
  const over = { blocks: { a: heads.blocks.a } };
  const object = { kind: 'document', id } as const;
  await api.saveDocument(id, [task('a', 'eins'), task('b', 'hier')]);
  expect(await api.syncAdoptedFrom(object, { blocks: { b: heads.blocks.b } })).toBeNull();
  api.testing.foreignEdit(id, [task('a', 'dort'), task('b', 'hier')], 'Laptop');
  await api.saveDocument(id, [task('a', 'dort'), task('b', 'hier 2')]);
  expect(await api.syncAdoptedFrom(object, over)).toBe('Laptop');
  expect(await api.syncAdoptedFrom(object, { blocks: { b: heads.blocks.b } })).toBeNull();
});
