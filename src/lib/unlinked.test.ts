import { createMemoryApi } from '../api/memory';
import type { BlockJson, Person } from '../api/types';
import { emptyPerson } from './people';
import { findUnlinked, findUnlinkedDocuments, HIDDEN_UNLINKED_SETTING, linkFirst, namePatterns } from './unlinked';

const person = (id: string, firstName: string, lastName: string, nickname = ''): Person =>
  ({ ...emptyPerson(), id, firstName, lastName, nickname, displayName: `${firstName} ${lastName}`.trim(), createdAt: 0, updatedAt: 0, deletedAt: null }) as Person;

const txt = (text: string, styles: Record<string, unknown> = {}) => ({ type: 'text', text, styles });
const para = (id: string, ...content: unknown[]): BlockJson => ({ id, type: 'paragraph', props: {}, content, children: [] });

const anna = person('a', 'Anna', 'Berger', 'Änni');
const max1 = person('m1', 'Max', 'Huber');
const max2 = person('m2', 'Max', 'Maier');
const lea = person('l', 'Lea', 'Novak');
const people = [anna, max1, max2, lea];

describe('namePatterns', () => {
  it('voller Name und Spitzname; Vorname allein nur, wenn eindeutig und ab drei Zeichen', () => {
    const labels = namePatterns(people).map((p) => `${p.personId}:${p.label}${p.weak ? '?' : ''}`);
    expect(labels).toEqual(expect.arrayContaining(['a:Anna Berger', 'a:Änni', 'a:Anna?', 'm1:Max Huber', 'm2:Max Maier', 'l:Lea Novak', 'l:Lea?']));
    expect(labels).not.toContain('m1:Max?');
    expect(namePatterns([person('x', 'Al', 'Bo')]).map((p) => p.label)).toEqual(['Al Bo']);
  });
});

describe('findUnlinked', () => {
  it('findet volle Namen (auch klein geschrieben, über Zeilenumbruch), Spitznamen und eindeutige Vornamen', () => {
    const blocks = [
      para('1', txt('Mit anna  berger gesprochen, dann mit Max Huber.')),
      { ...para('2', txt('Änni war auch da.')), children: [para('3', txt('Lea kommt später, Annabell nicht.'))] },
    ];
    const found = findUnlinked(blocks, people, new Set());
    const byId = Object.fromEntries(found.map((u) => [u.person.id, u]));
    expect(byId.a).toMatchObject({ blockId: '1', found: 'anna  berger', weak: false, count: 2 });
    expect(byId.m1).toMatchObject({ found: 'Max Huber', weak: false });
    expect(byId.l).toMatchObject({ blockId: '3', found: 'Lea', weak: true });
    expect(byId.m2).toBeUndefined();
    // Starke Treffer stehen vor schwachen.
    expect(found[found.length - 1].person.id).toBe('l');
  });

  it('Vorname allein ist ein Wort und genau so geschrieben; Teil eines vollen Namens zählt nicht doppelt', () => {
    const blocks = [para('1', txt('Annabell und anna und „Anna“ sowie Anna Berger.'))];
    const [u] = findUnlinked(blocks, people, new Set());
    // „Anna Berger“ (1) + „Anna“ in Anführungszeichen (1); „anna“ klein und „Annabell“ nicht.
    expect(u).toMatchObject({ found: 'Anna Berger', count: 2 });
  });

  it('übergeht erwähnte und ausgeblendete Personen, Links, Codeblöcke; liest Tabellenzellen', () => {
    const blocks: BlockJson[] = [
      para('1', txt('Lea Novak '), { type: 'personMention', props: { personId: 'l' } }),
      para('2', { type: 'link', href: 'https://x', content: [txt('Max Huber')] }),
      { id: '3', type: 'codeBlock', props: {}, content: [txt('Max Maier')], children: [] },
      {
        id: 't',
        type: 'table',
        props: {},
        content: { type: 'tableContent', rows: [{ cells: [{ type: 'tableCell', content: [txt('Anna Berger')], props: {} }, [txt('x')]] }] },
        children: [],
      },
    ];
    const found = findUnlinked(blocks, people, new Set(['l']), new Set());
    expect(found.map((u) => [u.person.id, u.blockId])).toEqual([['a', 't']]);
    expect(findUnlinked(blocks, people, new Set(['l']), new Set(['a']))).toEqual([]);
  });

  it('ein erwähnter voller Name belegt seine Stelle auch für den Vornamen einer anderen Person', () => {
    const anna2 = person('a2', 'Anna', 'Berger');
    const other = person('o', 'Berger', 'Xaver');
    const found = findUnlinked([para('1', txt('Anna Berger'))], [anna2, other], new Set(['a2']));
    expect(found).toEqual([]);
  });
});

describe('linkFirst', () => {
  const [annaFull] = namePatterns([anna]);

  it('ersetzt den ersten Treffer durch eine Erwähnung und behält die Formatierung', () => {
    const content = [txt('Vorher '), txt('mit Anna Berger und Anna Berger.', { bold: true })];
    expect(linkFirst(content, annaFull)).toEqual([
      txt('Vorher '),
      txt('mit ', { bold: true }),
      { type: 'personMention', props: { personId: 'a' } },
      txt(' und Anna Berger.', { bold: true }),
    ]);
    expect(linkFirst([txt('Anna Berger')], annaFull)).toEqual([{ type: 'personMention', props: { personId: 'a' } }]);
    expect(linkFirst([txt('niemand')], annaFull)).toBeNull();
  });

  it('funktioniert in Tabellenzellen (beide Zellformen)', () => {
    const table = { type: 'tableContent', rows: [{ cells: [[txt('x')], { type: 'tableCell', content: [txt('Anna Berger!')], props: { colspan: 1 } }] }] };
    const out = linkFirst(table, annaFull) as typeof table;
    expect(out.rows[0].cells[1]).toEqual({ type: 'tableCell', props: { colspan: 1 }, content: [{ type: 'personMention', props: { personId: 'a' } }, txt('!')] });
    expect(out.rows[0].cells[0]).toEqual([txt('x')]);
    expect(linkFirst({ type: 'tableContent', rows: [] }, annaFull)).toBeNull();
  });
});

describe('findUnlinkedDocuments', () => {
  it('liefert Dokumente mit dem Namen ohne Erwähnung, ohne ausgeblendete', async () => {
    let now = 1_000_000;
    const api = createMemoryApi(() => now);
    const p = await api.createPerson({ ...emptyPerson(), firstName: 'Anna', lastName: 'Berger' });
    const mk = async (blocks: BlockJson[]) => {
      now += 1000;
      const d = await api.createDocument('UTC', now);
      await api.saveDocument(d.id, blocks);
      return d.id;
    };
    const plain = await mk([para('1', txt('Treffen mit Anna Berger'))]);
    await mk([para('1', txt('Anna Berger und '), { type: 'personMention', props: { personId: p.id } })]);
    await mk([para('1', txt('Annabell war da'))]);
    const hidden = await mk([para('1', txt('Anna kommt'))]);
    expect((await findUnlinkedDocuments(api, p.id)).map((u) => [u.doc.id, u.found, u.weak])).toEqual([
      [hidden, 'Anna', true],
      [plain, 'Anna Berger', false],
    ]);
    await api.setSetting(HIDDEN_UNLINKED_SETTING, { [hidden]: [p.id] });
    expect((await findUnlinkedDocuments(api, p.id)).map((u) => u.doc.id)).toEqual([plain]);
  });
});
