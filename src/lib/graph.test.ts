import type { DocumentMeta, GraphData } from '../api/types';
import { buildGraph, DEFAULT_OPTIONS, docKey, matching, neighborhood, personKey, tagKey, timeTicks } from './graph';

const DAY = 86_400_000;
const BASE = new Date(2026, 11, 6, 14, 0).getTime();

function doc(id: string, title: string, anchorAt: number, kind: DocumentMeta['kind'] = 'note'): DocumentMeta {
  return {
    id,
    title,
    anchorAt,
    anchorTz: 'Europe/Berlin',
    snippet: '',
    tags: [],
    createdAt: anchorAt,
    updatedAt: anchorAt,
    deletedAt: null,
    openTasks: 0,
    nextDueAt: null,
    nextDueAllDay: false,
    agentCreated: false,
    agentChangedAt: null,
    kind,
  };
}

const data: GraphData = {
  documents: [doc('a', 'Alpha', BASE), doc('b', 'Beta', BASE + DAY), doc('c', 'Gamma', BASE + 5 * DAY), doc('t', 'Projekt', BASE, 'topic'), doc('o', 'Allein', BASE)],
  people: [{ id: 'p', displayName: 'Anna Berger' }],
  links: [
    ['a', 'b'],
    ['b', 'a'], // dieselbe Verbindung in der Gegenrichtung
    ['a', 't'],
    ['a', 'unbekannt'],
  ],
  tags: [
    ['b', 'verein'],
    ['c', 'verein'],
    ['unbekannt', 'x'],
  ],
  mentions: [
    ['c', 'p'],
    ['a', 'gelöscht'],
  ],
};

describe('buildGraph', () => {
  it('baut Knoten aller Arten und zählt einen Link in beide Richtungen einmal', () => {
    const g = buildGraph(data);
    expect(g.nodes.map((n) => [n.key, n.kind, n.label, n.degree])).toEqual([
      ['doc:a', 'note', 'Alpha', 2],
      ['doc:b', 'note', 'Beta', 2],
      ['doc:c', 'note', 'Gamma', 2],
      ['doc:t', 'topic', 'Projekt', 1],
      ['doc:o', 'note', 'Allein', 0],
      ['tag:verein', 'tag', '#verein', 2],
      ['person:p', 'person', 'Anna Berger', 1],
    ]);
    expect(g.edges).toEqual([
      { source: 'doc:a', target: 'doc:b', kind: 'link' },
      { source: 'doc:a', target: 'doc:t', kind: 'link' },
      { source: 'doc:b', target: 'tag:verein', kind: 'tag' },
      { source: 'doc:c', target: 'tag:verein', kind: 'tag' },
      { source: 'doc:c', target: 'person:p', kind: 'mention' },
    ]);
    // Themen, Tags und Personen haben keine Zeit.
    expect(g.nodes.filter((n) => n.at === null).map((n) => n.key)).toEqual(['doc:t', 'tag:verein', 'person:p']);
  });

  it('blendet Themen, Tags, Personen und Dokumente ohne Verbindung aus', () => {
    const g = buildGraph(data, { tags: false, people: false, topics: false, orphans: false });
    expect(g.nodes.map((n) => n.key)).toEqual(['doc:a', 'doc:b']);
    expect(g.edges).toEqual([{ source: 'doc:a', target: 'doc:b', kind: 'link' }]);
    // Ohne Tags und Personen hat Gamma keine Verbindung mehr.
    expect(buildGraph(data, { ...DEFAULT_OPTIONS, tags: false, people: false }).nodes.find((n) => n.key === 'doc:c')?.degree).toBe(0);
  });

  it('nennt die Schlüssel nach Art', () => {
    expect([docKey('x'), tagKey('x'), personKey('x')]).toEqual(['doc:x', 'tag:x', 'person:x']);
  });
});

describe('neighborhood', () => {
  const g = buildGraph(data);

  it('Tiefe 1: direkte Nachbarn, Grad neu gezählt', () => {
    const n = neighborhood(g, 'doc:b', 1);
    expect(n.nodes.map((x) => [x.key, x.degree])).toEqual([
      ['doc:a', 1],
      ['doc:b', 2],
      ['tag:verein', 1],
    ]);
    expect(n.edges).toHaveLength(2);
  });

  it('Tiefe 2 erreicht auch Notizen über einen gemeinsamen Tag', () => {
    const keys = neighborhood(g, 'doc:b', 2).nodes.map((x) => x.key);
    expect(keys).toEqual(['doc:a', 'doc:b', 'doc:c', 'doc:t', 'tag:verein']);
  });

  it('begrenzt auf max Knoten und nimmt die zeitlich nächsten zuerst', () => {
    const many: GraphData = {
      documents: [doc('z', 'Mitte', BASE), ...[5, 1, 3].map((d) => doc(`n${d}`, `Notiz ${d}`, BASE + d * DAY))],
      people: [],
      links: [],
      tags: [
        ['z', 'k'],
        ['n5', 'k'],
        ['n1', 'k'],
        ['n3', 'k'],
      ],
      mentions: [],
    };
    const n = neighborhood(buildGraph(many), 'doc:z', 2, 4);
    expect(n.nodes.map((x) => x.key).sort()).toEqual(['doc:n1', 'doc:n3', 'doc:z', 'tag:k']);
  });

  it('liefert nichts für einen unbekannten Knoten', () => {
    expect(neighborhood(g, 'doc:fehlt', 2)).toEqual({ nodes: [], edges: [] });
  });
});

describe('matching', () => {
  const g = buildGraph(data);
  it('sucht ohne Groß-/Kleinschreibung, # findet Tags', () => {
    expect(matching(g, 'al').map((n) => n.key)).toEqual(['doc:a', 'doc:o']);
    expect(matching(g, '#VER').map((n) => n.key)).toEqual(['tag:verein']);
    expect(matching(g, '   ')).toEqual([]);
  });
});

describe('timeTicks', () => {
  it('Tage bei kurzer Spanne, ab zwei Wochen wöchentlich', () => {
    const days = timeTicks(BASE, BASE + 3 * DAY);
    expect(days.map((x) => new Date(x.at).getDate())).toEqual([7, 8, 9]);
    const weeks = timeTicks(BASE, BASE + 30 * DAY);
    expect(weeks.map((x) => (x.at - weeks[0].at) / DAY)).toEqual([0, 7, 14, 21, 28].map((d) => expect.closeTo(d, 0)));
  });

  it('Monate bei einigen Monaten, über 18 Monate nur jedes Quartal', () => {
    const from = new Date(2026, 0, 15).getTime();
    expect(timeTicks(from, new Date(2026, 5, 1).getTime()).map((x) => new Date(x.at).getMonth())).toEqual([1, 2, 3, 4, 5]);
    const quarters = timeTicks(from, new Date(2027, 11, 31).getTime()).map((x) => new Date(x.at).getMonth());
    expect(quarters.length).toBeGreaterThan(0);
    expect(quarters.every((m) => m % 3 === 0)).toBe(true);
  });

  it('Jahre bei langer Spanne; leere Spanne ohne Markierung', () => {
    expect(timeTicks(new Date(2020, 5, 1).getTime(), new Date(2026, 0, 2).getTime()).map((x) => x.label)).toEqual(['2021', '2022', '2023', '2024', '2025', '2026']);
    expect(timeTicks(BASE, BASE)).toEqual([]);
  });
});
