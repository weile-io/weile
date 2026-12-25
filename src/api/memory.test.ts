import { emptyPerson, personData } from '../lib/people';
import type { BlockJson, LoadedDocument, SaveBase, SaveResult } from './types';
import { createMemoryApi } from './memory';
import { applyTaskEdit, extractBlocks } from '../lib/blocks';
import { editBase, mergedBase, saveBase, savedBase } from '../lib/editBase';

const TZ = 'Europe/Berlin';
const txt = (t: string) => ({ type: 'text', text: t, styles: {} });
const p = (id: string, ...content: unknown[]): BlockJson => ({ id, type: 'paragraph', props: {}, content, children: [] });

function setup() {
  let t = 1_000_000;
  const api = createMemoryApi(() => t);
  return { api, tick: (ms = 1000) => (t += ms), now: () => t };
}

describe('extractBlocks', () => {
  it('liest Text, Links und Tags inkl. Kinder', () => {
    const blocks: BlockJson[] = [
      { ...p('a', txt('Hallo '), { type: 'docLink', props: { documentId: 'd2' } }, { type: 'tag', props: { name: '#Verein' } }), children: [p('b', txt('Kind'), { type: 'tag', props: { name: '' } })] },
    ];
    expect(extractBlocks(blocks)).toEqual({ text: 'Hallo #verein Kind', links: ['d2'], tags: ['verein'], people: [] });
  });

  it('liest erwähnte Personen; Name nur, wenn bekannt', () => {
    const mention = (personId: string) => ({ type: 'personMention', props: { personId } });
    const blocks = [p('a', txt('Mit'), mention('p1'), mention('p2'), mention(''))];
    expect(extractBlocks(blocks)).toEqual({ text: 'Mit', links: [], tags: [], people: ['p1', 'p2'] });
    expect(extractBlocks(blocks, (id) => (id === 'p1' ? 'Anna Müller' : null)).text).toBe('Mit @Anna Müller');
  });
});

describe('createMemoryApi', () => {
  it('legt an, speichert, meldet Unterschiede und Historie', async () => {
    const { api, tick } = setup();
    const m = await api.createDocument(TZ);
    expect(m.anchorAt).toBe(1_000_000);
    tick();
    expect(await api.saveDocument(m.id, [p('a', txt('1'))])).toEqual({ created: ['a'], updated: [], deleted: [], structureChanged: true });
    tick();
    expect(await api.saveDocument(m.id, [p('a', txt('1'))])).toEqual({ created: [], updated: [], deleted: [], structureChanged: false });
    tick();
    const r = await api.saveDocument(m.id, [p('b', txt('2')), p('a', txt('eins'))]);
    expect(r).toMatchObject({ created: ['b'], updated: ['a'], structureChanged: true });
    const h = await api.history(m.id);
    expect(h).toHaveLength(2);
    expect((await api.documentAt(m.id, h[0].at))[0].id).toBe('a');
    expect(await api.documentAt(m.id, 0)).toEqual([]);
    await api.restoreVersion(m.id, h[0].at);
    expect((await api.getDocument(m.id)).blocks.map((b) => b.id)).toEqual(['a']);
    await api.saveDocument(m.id, []);
    expect((await api.saveDocument(m.id, [])).deleted).toEqual([]);
  });

  it('Titel, Ankerzeit, Liste, Tag-Filter, Suche, Vorschläge', async () => {
    const { api } = setup();
    const a = await api.createDocument(TZ, 100);
    const b = await api.createDocument(TZ, 300);
    await api.setTitle(a.id, 'Verein Planung');
    await api.saveDocument(b.id, [p('x', txt('Turnier '), { type: 'tag', props: { name: 'verein' } })]);
    expect((await api.setAnchor(a.id, 200, 'UTC')).anchorTz).toBe('UTC');
    await expect(api.setAnchor(a.id, 1, ' ')).rejects.toThrow();
    await expect(api.createDocument('')).rejects.toThrow();
    expect((await api.listDocuments()).map((m) => m.id)).toEqual([b.id, a.id]);
    expect((await api.listDocuments({ from: 250 })).map((m) => m.id)).toEqual([b.id]);
    expect((await api.listDocuments({ to: 250 })).map((m) => m.id)).toEqual([a.id]);
    expect((await api.listDocuments({ tag: '#VEREIN' })).map((m) => m.id)).toEqual([b.id]);
    expect((await api.search('planung')).map((m) => m.id)).toEqual([a.id]);
    expect(await api.search('verein')).toHaveLength(2);
    expect((await api.search('#verein turnier')).map((m) => m.id)).toEqual([b.id]);
    expect(await api.search('  ')).toEqual([]);
    expect((await api.suggestDocuments('', 290, b.id)).map((m) => m.id)).toEqual([a.id]);
    expect(await api.allTags()).toEqual([['verein', 1]]);
  });

  it('Kontext: nah, parallel, Backlinks', async () => {
    const { api, tick } = setup();
    const me = await api.createDocument(TZ, 10_000);
    const near = await api.createDocument(TZ, 12_000);
    const far = await api.createDocument(TZ, 99_000_000);
    await api.saveDocument(me.id, [p('a', { type: 'tag', props: { name: 'x' } })]);
    await api.saveDocument(near.id, [p('a', { type: 'tag', props: { name: 'x' } }), p('l', { type: 'docLink', props: { documentId: me.id } })]);
    tick(60 * 60_000);
    await api.saveDocument(far.id, [p('a', txt('später'))]);
    const n = await api.near(me.id, 5000);
    expect(n.map((d) => [d.id, d.deltaMs, d.sharedTags])).toEqual([[near.id, 2000, ['x']]]);
    expect((await api.parallel(me.id)).map((d) => d.id)).toEqual([near.id]);
    expect((await api.backlinks(me.id)).map((d) => d.id)).toEqual([near.id]);
  });

  it('Papierkorb und Einstellungen', async () => {
    const { api } = setup();
    const a = await api.createDocument(TZ);
    const b = await api.createDocument(TZ);
    await expect(api.purge(a.id)).rejects.toThrow();
    await api.trash(a.id);
    await expect(api.saveDocument(a.id, [])).rejects.toThrow();
    expect((await api.listTrash()).map((m) => m.id)).toEqual([a.id]);
    await api.restore(a.id);
    await api.trash(a.id);
    await api.purge(a.id);
    await expect(api.getDocument(a.id)).rejects.toThrow(/Nicht gefunden/);
    await api.trash(b.id);
    expect(await api.emptyTrash()).toBe(1);
    expect(await api.getSetting('k')).toBeNull();
    await api.setSetting('k', { h: 12 });
    expect(await api.getSetting('k')).toEqual({ h: 12 });
  });

  it('geteilte Einstellungen einzeln; die allgemeinen Befehle lehnen sie ab', async () => {
    const api = createMemoryApi();
    expect(await api.sharedSettings()).toEqual({ contextWindowHours: null, myEmails: [], unlinkedHidden: {} });
    await api.setContextWindow(72);
    await api.setMyEmail(' Privat@Example.net ', true);
    await api.setMyEmail('ich@example.org', true);
    await api.setMyEmail('alt@example.org', true);
    await api.setMyEmail('ALT@example.org', false);
    await api.hideUnlinked('d1', 'p2');
    await api.hideUnlinked('d1', 'p1');
    await api.hideUnlinked('d1', 'p2');
    expect(await api.sharedSettings()).toEqual({
      contextWindowHours: 72,
      myEmails: ['ich@example.org', 'privat@example.net'],
      unlinkedHidden: { d1: ['p1', 'p2'] },
    });
    await expect(api.setMyEmail(' ', true)).rejects.toThrow('Adresse fehlt');
    // Wie im Kern: Der Schlüssel trennt Dokument und Person am ersten Doppelpunkt und hat höchstens 512 Zeichen.
    for (const [doc, person] of [['', 'p'], ['d:1', 'p'], ['d', ''], ['d', 'p'.repeat(512)]]) {
      await expect(api.hideUnlinked(doc, person)).rejects.toThrow('Ungültig');
    }
    expect((await api.sharedSettings()).unlinkedHidden).toEqual({ d1: ['p1', 'p2'] });
    for (const key of ['contextWindowHours', 'reminderTime', 'calendar.myEmails', 'calendar.myEmails:a@example.org', 'unlinkedHidden', 'mailInbox:dev-a']) {
      await expect(api.getSetting(key)).rejects.toThrow(key);
      await expect(api.setSetting(key, [])).rejects.toThrow(key);
    }
    await api.setSetting('mailInbox', {});
  });
});

it('jede eigene Änderung an geteilten Einstellungen wird gemeldet, eine abgelehnte nicht', async () => {
  const api = createMemoryApi();
  const heard = vi.fn();
  const off = api.onSettingsChanged(heard);
  await api.setContextWindow(72);
  expect(heard).toHaveBeenCalledTimes(1);
  await api.setMyEmail('ich@example.org', true);
  expect(heard).toHaveBeenCalledTimes(2);
  await api.hideUnlinked('d1', 'p1');
  expect(heard).toHaveBeenCalledTimes(3);
  await expect(api.setMyEmail(' ', true)).rejects.toThrow();
  await expect(api.hideUnlinked('', 'p1')).rejects.toThrow();
  await api.sharedSettings();
  expect(heard).toHaveBeenCalledTimes(3);
  off();
  await api.setContextWindow(24);
  expect(heard).toHaveBeenCalledTimes(3);
});

describe('Suchauszug', () => {
  it('markiert den ersten Treffer und schneidet davor ab', async () => {
    const api = createMemoryApi(() => 0);
    const m = await api.createDocument('UTC', 0);
    const text = 'x'.repeat(60) + ' Ziel danach';
    await api.saveDocument(m.id, [{ id: 'a', type: 'paragraph', props: {}, content: [{ type: 'text', text, styles: {} }], children: [] }]);
    const [hit] = await api.search('ziel');
    expect(hit.excerpt).toBe('…' + 'x'.repeat(39) + ' \u0002Ziel\u0003 danach');
    const [kurz] = await api.search('danach');
    expect(kurz.excerpt.startsWith('…')).toBe(true);
    await api.setTitle(m.id, 'Titel');
    // Wie im Kern: Der Auszug kommt aus der Zeile des Suchindex, die trifft, hier dem Titel.
    expect((await api.search('titel'))[0].excerpt).toBe('\u0002Titel\u0003');
  });
});

describe('Speichern mit Ausgangsstand', () => {
  const task = (id: string, text: string, checked = false): BlockJson => ({ ...p(id, txt(text)), type: 'checkListItem', props: { checked } });
  const edited = (d: Pick<LoadedDocument, 'blocks' | 'heads'>, ...ids: string[]) =>
    ids.map((id) => ({ id, heads: d.heads.blocks[id] ?? null, before: d.blocks.find((b) => b.id === id) ?? null }));
  const base = (d: Pick<LoadedDocument, 'blocks' | 'heads'>, ...ids: string[]): SaveBase => ({ meta: d.heads.meta, edited: edited(d, ...ids), removed: [], structure: null });
  const open = async (...blocks: BlockJson[]) => {
    const { api, tick } = setup();
    const { id } = await api.createDocument(TZ);
    await api.saveDocument(id, blocks);
    await api.documentOpened(id);
    return { api, id, tick, doc: await api.getDocument(id) };
  };

  it('foreign edit is kept when saving with a base', async () => {
    const { api, id, doc } = await open(p('a', txt('eins')), p('b', txt('zwei')), p('c', txt('drei')));
    const changed = vi.fn();
    api.onDocumentsChanged(changed);
    api.testing.foreignEdit(id, [p('neu', txt('dazu')), p('a', txt('eins')), p('b', txt('zwei von dort'))]);
    expect(changed).toHaveBeenCalledTimes(1);
    const sent = [p('a', txt('eins von hier')), p('b', txt('zwei')), p('c', txt('drei'))];
    const r = await api.saveDocument(id, sent, base(doc, 'a'));
    const now = await api.getDocument(id);
    expect(now.blocks).toEqual([p('neu', txt('dazu')), p('a', txt('eins von hier')), p('b', txt('zwei von dort'))]);
    // Inhalt, Titel und Marken gehören zu demselben Stand.
    expect(r.merged).toEqual({ title: '', blocks: now.blocks, heads: now.heads });
    expect(r.saved).toEqual({ a: now.heads.blocks.a });
    expect(api.testing.conflicts).toEqual([]);
  });

  it('nichts Fremdes: kein `merged`, und die Marke aus `saved` trägt die nächste Speicherung', async () => {
    const { api, id, doc } = await open(p('a', txt('eins')));
    const r = await api.saveDocument(id, [p('a', txt('zwei'))], base(doc, 'a'));
    expect(r).toEqual({ created: [], updated: ['a'], deleted: [], structureChanged: false, saved: { a: expect.any(String) } });
    const next = { ...base(doc), edited: [{ id: 'a', heads: r.saved!.a, before: p('a', txt('zwei')) }] };
    await api.saveDocument(id, [p('a', txt('drei'))], next);
    expect((await api.getDocument(id)).blocks).toEqual([p('a', txt('drei'))]);
    expect(api.testing.conflicts).toEqual([]);
  });

  it('je Feld: Haken dort und Text hier gelten beide; derselbe Text bleibt wählbar', async () => {
    const { api, id, doc } = await open(task('a', 'eins'), task('b', 'zwei'));
    api.testing.foreignEdit(id, [task('a', 'eins', true), task('b', 'von dort')], 'Laptop');
    await api.saveDocument(id, [task('a', 'eins!'), task('b', 'von hier')], base(doc, 'a', 'b'));
    expect((await api.getDocument(id)).blocks).toEqual([task('a', 'eins!', true), task('b', 'von hier')]);
    expect(api.testing.conflicts).toEqual([{ id, block: 'b', field: 'content', value: [txt('von dort')], device: 'Laptop' }]);
  });

  it('ein eigener Haken neben fremdem Text macht ihn nicht bekannt', async () => {
    const { api, id, doc } = await open(task('a', 'eins'));
    api.testing.foreignEdit(id, [task('a', 'von dort')]);
    const r = await api.saveDocument(id, [task('a', 'eins', true)], base(doc, 'a'));
    const next = { ...base(doc), edited: [{ id: 'a', heads: r.saved!.a, before: task('a', 'eins', true) }] };
    await api.saveDocument(id, [task('a', 'von hier', true)], next);
    expect(api.testing.conflicts).toMatchObject([{ field: 'content', value: [txt('von dort')] }]);
  });

  it('entfernt nur, was der Editor kannte, und holt drüben Gelöschtes mit einer Bearbeitung zurück', async () => {
    const { api, id, doc } = await open(p('a', txt('eins')), p('b', txt('zwei')), p('c', txt('drei')));
    api.testing.foreignEdit(id, [p('a', txt('eins von dort')), p('b', txt('zwei'))]);
    const b = { ...base(doc, 'c'), removed: edited(doc, 'a', 'b'), structure: doc.heads.structure };
    const r = await api.saveDocument(id, [p('c', txt('drei von hier'))], b);
    expect((await api.getDocument(id)).blocks).toEqual([p('a', txt('eins von dort')), p('c', txt('drei von hier'))]);
    expect(r.merged).toBeDefined();
    expect(api.testing.conflicts.map((c) => [c.block, c.field])).toEqual([['c', 'deleted'], ['a', 'deleted']]);
  });

  it('ein trotz des Löschens stehen gebliebener Block gilt danach nicht als bekannt', async () => {
    const { api, id, doc } = await open(p('a', txt('eins')));
    api.testing.foreignEdit(id, [p('a', txt('eins von dort'))]);
    const remove = (heads: string) => ({ ...base(doc), removed: [{ ...edited(doc, 'a')[0], heads }], structure: doc.heads.structure });
    const r = await api.saveDocument(id, [], remove(doc.heads.blocks.a));
    await api.saveDocument(id, [], remove(r.saved!.a));
    expect((await api.getDocument(id)).blocks).toEqual([p('a', txt('eins von dort'))]);
  });

  it('eine ausstehende Aufgaben-Änderung ist keine Eingabe des Editors und bleibt', async () => {
    const { api, id, doc } = await open(task('t', 'Milch'));
    await api.setTaskChecked(id, 't', true);
    const r = await api.saveDocument(id, [task('t', 'Milch und Brot')], base(doc, 't'));
    expect((await api.getDocument(id)).blocks).toEqual([task('t', 'Milch und Brot', true)]);
    expect(r.merged?.blocks).toEqual([task('t', 'Milch und Brot', true)]);
    // Drüben zurückgenommen: Der Editor, der den Haken nie sah, setzt ihn nicht wieder.
    api.testing.foreignEdit(id, [task('t', 'Milch und Brot')]);
    const next = { ...base(doc), edited: [{ id: 't', heads: r.saved!.t, before: task('t', 'Milch und Brot') }] };
    await api.saveDocument(id, [task('t', 'Milch und Brot!')], next);
    expect((await api.getDocument(id)).blocks).toEqual([task('t', 'Milch und Brot!')]);
    expect(api.testing.conflicts).toEqual([]);
  });

  it('aus `merged` übernommen, lässt sich eine Aufgaben-Änderung zurücknehmen', async () => {
    const { api, id, doc } = await open(task('t', 'Milch'));
    await api.setTaskChecked(id, 't', true);
    const typed = [task('t', 'Milch und Brot')];
    const { merged } = await api.saveDocument(id, typed, base(doc, 't'));
    await api.saveDocument(id, typed, base(merged!, 't'));
    expect((await api.getDocument(id)).blocks).toEqual(typed);
  });

  it('eine übernommene Aufgaben-Änderung und ein angehängter Block bekommen ein Paar', async () => {
    const { api, id, doc } = await open(task('t', 'Milch'));
    await api.setTaskChecked(id, 't', true);
    await api.appendBlocks(id, [task('u', 'Brot')]);
    const sent = [task('t', 'Milch', true), task('u', 'Brot')];
    const r = await api.saveDocument(id, sent, { ...base(doc, 't', 'u'), structure: doc.heads.structure });
    expect(r.merged).toBeUndefined();
    expect(Object.keys(r.saved!)).toEqual(['t', 'u']);
    const next = { ...base(doc), edited: sent.map((before) => ({ id: before.id, heads: r.saved![before.id], before })) };
    await api.saveDocument(id, [task('t', 'Milch'), task('u', 'Brot und Butter')], next);
    expect((await api.getDocument(id)).blocks).toEqual([task('t', 'Milch'), task('u', 'Brot und Butter')]);
    expect(api.testing.conflicts).toEqual([]);
  });

  /** Ein Editor, der bei seinem Inhalt bleibt. */
  const editor = async (...blocks: BlockJson[]) => {
    const { api, id, tick, doc } = await open(...blocks);
    let now = editBase(doc);
    const send = async (sent: BlockJson[]) => {
      const given = saveBase(now, sent);
      const r = await api.saveDocument(id, sent, given);
      now = savedBase(now, sent, given, r);
      return r;
    };
    const fail = async (sent: BlockJson[]) => {
      api.testing.failNextSave();
      const before = await api.getDocument(id);
      await expect(send(sent)).rejects.toThrow(/Datenbankfehler/);
      expect(await api.getDocument(id)).toEqual(before);
    };
    const adopt = (r: SaveResult) => (now = mergedBase(now, r.merged!));
    const reload = async () => (now = editBase(await api.getDocument(id, { forEditor: true })));
    return { api, id, tick, send, fail, adopt, reload, stored: async () => (await api.getDocument(id)).blocks };
  };
  const DUE = { at: 1_800_000_000_000, allDay: true, tz: TZ };
  const due = (b: BlockJson): BlockJson => ({ ...b, ...applyTaskEdit(b, { kind: 'due', due: DUE }) });

  it('ein in einer gescheiterten Speicherung übernommener Haken lässt sich zurücknehmen', async () => {
    const e = await editor(task('t', 'Milch'));
    await e.api.setTaskChecked(e.id, 't', true);
    await e.fail([task('t', 'Milch', true)]);
    const r = await e.send([task('t', 'Milch', true)]);
    expect(r.saved).toEqual({ t: (await e.api.getDocument(e.id)).heads.blocks.t });
    await e.send([task('t', 'Milch')]);
    expect(await e.stored()).toEqual([task('t', 'Milch')]);
    expect(e.api.testing.conflicts).toEqual([]);
  });

  it('vor der Wiederholung zurückgenommen, wird der Haken nicht wieder gesetzt', async () => {
    for (const text of ['Milch', 'Milch und Brot']) {
      const e = await editor(p('a', txt('eins')), task('t', 'Milch'));
      await e.api.setTaskChecked(e.id, 't', true);
      await e.fail([p('a', txt('eins')), task('t', 'Milch', true)]);
      await e.send([p('a', txt('zwei')), task('t', text)]);
      expect(await e.stored()).toEqual([p('a', txt('zwei')), task('t', text)]);
      expect((await e.send([p('a', txt('drei')), task('t', text)])).merged).toBeUndefined();
      expect(await e.stored()).toEqual([p('a', txt('drei')), task('t', text)]);
      expect(e.api.testing.conflicts).toEqual([]);
    }
  });

  it('zwei ausstehende Änderungen, nacheinander übernommen, lassen sich zurücknehmen', async () => {
    for (const early of [false, true]) {
      const e = await editor(task('t', 'Milch'));
      await e.api.setTaskChecked(e.id, 't', true);
      await e.api.setTaskDue(e.id, 't', DUE);
      await e.send([task('t', 'Milch', true)]);
      expect(await e.stored()).toEqual([due(task('t', 'Milch', true))]);
      await e.send([early ? task('t', 'Milch') : due(task('t', 'Milch', true))]);
      await e.send([due(task('t', 'Milch'))]);
      expect(await e.stored()).toEqual([due(task('t', 'Milch'))]);
      expect(e.api.testing.conflicts).toEqual([]);
    }
  });

  it('ein angehängter Block lässt sich nach einer gescheiterten Speicherung löschen', async () => {
    for (const retry of [true, false]) {
      const e = await editor(p('a', txt('eins')));
      await e.api.appendBlocks(e.id, [task('t', 'Milch')]);
      await e.fail([p('a', txt('eins')), task('t', 'Milch')]);
      if (retry) await e.send([p('a', txt('eins')), task('t', 'Milch')]);
      await e.send([p('a', txt('eins'))]);
      await e.send([p('a', txt('zwei'))]);
      expect(await e.stored()).toEqual([p('a', txt('zwei'))]);
      expect(e.api.testing.conflicts).toEqual([]);
    }
  });

  it('Fälligkeit und Getipptes nach einer gescheiterten Speicherung ergeben keinen Konflikt', async () => {
    const e = await editor(task('t', 'Milch'));
    await e.api.setTaskDue(e.id, 't', DUE);
    await e.fail([due(task('t', 'Milch'))]);
    const typed = { ...due(task('t', 'Milch')), content: [txt('Frische '), ...(due(task('t', 'Milch')).content as unknown[])] };
    await e.send([typed]);
    expect(await e.stored()).toEqual([typed]);
    expect(e.api.testing.conflicts).toEqual([]);
  });

  it('ein drüben zurückgenommener, aus `merged` übernommener Haken wird nicht wieder gesetzt', async () => {
    const e = await editor(p('a', txt('eins')), task('t', 'Milch'));
    await e.api.setTaskChecked(e.id, 't', true);
    e.api.testing.foreignEdit(e.id, [p('a', txt('eins')), task('t', 'von dort')]);
    e.adopt(await e.send([p('a', txt('zwei')), task('t', 'Milch')]));
    const typed = [p('a', txt('zwei')), task('t', 'von dort!')];
    await e.send(typed);
    expect(await e.stored()).toEqual(typed);
    expect(e.api.testing.conflicts).toEqual([]);
  });

  it('neu geladen, steht ein Haken nicht mehr aus, auch wenn danach noch etwas kam', async () => {
    type E = Awaited<ReturnType<typeof editor>>;
    const cases: [(e: E) => unknown, string][] = [
      [(e) => e.api.testing.foreignEdit(e.id, [task('t', 'Milch')]), 'Milch und Brot'],
      [async (e) => e.api.restoreVersion(e.id, (await e.api.history(e.id))[0].at), 'Milch und Brot'],
      [(e) => e.api.testing.foreignEdit(e.id, [task('t', 'von dort', true)]), 'von dort'],
    ];
    for (const [then, typed] of cases) {
      const e = await editor(task('t', 'Milch'));
      e.tick();
      await e.api.setTaskChecked(e.id, 't', true);
      await then(e);
      await e.reload();
      expect((await e.send([task('t', typed)])).merged).toBeUndefined();
      expect(await e.stored()).toEqual([task('t', typed)]);
      expect(e.api.testing.conflicts).toEqual([]);
    }
  });

  it('beiderseits gelöscht, ist Rückgängig eine Eingabe', async () => {
    const e = await editor(p('a', txt('eins')), p('b', txt('zwei')));
    e.api.testing.foreignEdit(e.id, [p('a', txt('eins'))]);
    expect((await e.send([p('a', txt('eins'))])).saved).toBeUndefined();
    await e.send([p('a', txt('eins')), p('b', txt('zwei'))]);
    expect(await e.stored()).toEqual([p('a', txt('eins')), p('b', txt('zwei'))]);
  });

  it('stand die Eingabe durch eine fremde Fassung da, nennt `saved` den Block nicht', async () => {
    const e = await editor(task('t', 'Milch'));
    e.api.testing.foreignEdit(e.id, [task('t', 'Milch', true)]);
    expect((await e.send([task('t', 'Milch', true)])).saved).toBeUndefined();
  });

  it('vergleicht so streng wie der Kern: `null` ist eine Angabe', async () => {
    const at = (props: Record<string, unknown>): BlockJson => ({ ...p('a', txt('eins')), props });
    const e = await editor(at({}));
    expect((await e.send([at({ start: null })])).updated).toEqual(['a']);
    expect(await e.stored()).toEqual([at({ start: null })]);
    e.api.testing.foreignEdit(e.id, [at({})]);
    const r = await e.send([at({ start: null })]);
    expect(r.merged?.blocks).toEqual([at({})]);
  });

  it('`saved` und `merged` nennen dieselbe Marke, auch wenn dem Gesendeten eine Änderung fehlte', async () => {
    const e = await editor(task('t', 'Milch'));
    await e.api.setTaskChecked(e.id, 't', true);
    const r = await e.send([task('t', 'Milch und Brot')]);
    expect(r.saved!.t).toBe(r.merged!.heads.blocks.t);
  });

  it('`documents-changed` nennt die Notiz', async () => {
    const e = await editor(p('a', txt('eins')));
    const changed = vi.fn();
    e.api.onDocumentsChanged(changed);
    e.api.testing.foreignEdit(e.id, [p('a', txt('zwei'))]);
    e.api.emit('documents-changed');
    expect(changed.mock.calls).toEqual([[e.id], ['']]);
  });

  it('Papierkorb: Eine Bearbeitung holt die Notiz zurück, außer der Editor wusste davon', async () => {
    const { api, id, doc } = await open(p('a', txt('eins')));
    await api.trash(id);
    const known = await api.getDocument(id);
    await expect(api.saveDocument(id, [p('a', txt('zwei'))], base(known, 'a'))).rejects.toThrow(/Papierkorb/);
    await expect(api.saveDocument(id, doc.blocks, base(doc, 'a'))).rejects.toThrow(/Papierkorb/);
    const r = await api.saveDocument(id, [p('a', txt('zwei'))], base(doc, 'a'));
    expect(r.merged?.blocks).toEqual([p('a', txt('zwei'))]);
    expect((await api.getDocument(id)).deletedAt).toBeNull();
  });

  it('eine unlesbare Marke speichert nichts', async () => {
    const { api, id, doc } = await open(p('a', txt('eins')));
    const b = base(doc, 'a');
    b.edited[0].heads = 'kaputt';
    await expect(api.saveDocument(id, [p('a', txt('zwei'))], b)).rejects.toThrow(/Ausgangsstand/);
    expect(await api.getDocument(id)).toEqual(doc);
  });

  it('Titel: Ergebnis ist das nächste Paar, auch wenn nichts zu schreiben war', async () => {
    const { api, id, doc } = await open();
    await api.setTitle(id, 'Von dort');
    const old = { before: '', heads: doc.heads.meta };
    const same = await api.setTitle(id, '', old);
    expect([same.title, same.heads]).toEqual(['Von dort', (await api.getDocument(id)).heads.meta]);
    expect((await api.setTitle(id, 'Von hier', old)).title).toBe('Von hier');
    expect(api.testing.conflicts).toMatchObject([{ id, block: null, field: 'title', value: 'Von dort' }]);
    await api.setTitle(id, 'Danach', { before: same.title, heads: (await api.getDocument(id)).heads.meta });
    expect(api.testing.conflicts).toHaveLength(1);
  });

  it('Person: nur die hier geänderten Felder zählen', async () => {
    const { api } = setup();
    const { id } = await api.createPerson({ ...emptyPerson(), firstName: 'Anna', lastName: 'Berg' });
    const shown = await api.getPerson(id);
    await api.updatePerson(id, { ...personData(shown), company: 'Firma B' });
    const r = await api.updatePerson(id, { ...personData(shown), lastName: 'Berger' }, { before: personData(shown), heads: shown.heads });
    expect([r.lastName, r.company, r.displayName]).toEqual(['Berger', 'Firma B', 'Anna Berger']);
    expect(r).toEqual(await api.getPerson(id));
    expect(api.testing.conflicts).toEqual([]);
  });
});

test('Mail-Eingang: übernehmen und ausgeschaltet werden', async () => {
  const api = createMemoryApi();
  const told = vi.fn();
  const off = api.onSyncNotice(told);
  const config = { enabled: true, host: 'imap.example.org', port: 993, username: 'u', allowedSenders: ['ich@example.org'] };
  const [pc, mac] = [{ deviceId: 'a', name: 'PC' }, { deviceId: 'b', name: 'Mac' }];
  api.putMailOthers([pc, mac]);
  // Nur einschalten nimmt den anderen etwas ab, wie in der App.
  expect((await api.saveMailInbox({ ...config, enabled: false }, 'geheim', ['a'])).others).toEqual([pc, mac]);
  api.turnMailOff('PC');
  expect(told).not.toHaveBeenCalled();
  expect((await api.saveMailInbox(config, null)).others).toEqual([pc, mac]);
  expect((await api.saveMailInbox(config, null, ['a', 'x'])).others).toEqual([mac]);
  api.turnMailOff('PC');
  // Wer ihn für eingeschaltet hielt, schaltet ihn nicht wieder ein; neu einschalten oder `turnOff` schon.
  expect((await api.saveMailInbox(config, null, [], true)).config.enabled).toBe(false);
  expect((await api.saveMailInbox(config, null, [], false)).config.enabled).toBe(true);
  api.turnMailOff('PC');
  expect((await api.saveMailInbox(config, null, ['b'], true)).config.enabled).toBe(true);
  expect(told).toHaveBeenCalledTimes(2);
  told.mockClear();
  api.turnMailOff('PC');
  api.turnMailOff('PC');
  expect((await api.mailInboxInfo()).config).toEqual({ ...config, enabled: false });
  expect(told.mock.calls).toEqual([[{ kind: 'mailTurnedOff', object: null, title: '', device: 'PC' }]]);
  off();
});
