import type { BlockJson } from './types';
import { createMemoryApi } from './memory';
import { extractBlocks } from '../lib/blocks';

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
