// Graphansicht: aus den Daten des Kerns Knoten und Kanten bauen, filtern, die Umgebung eines
// Dokuments bestimmen und die Zeitachse beschriften. Ohne Layout und Zeichnen (siehe GraphCanvas).

import type { DocumentMeta, GraphData } from '../api/types';
import { documentLabel } from '../editor/docLinkStore';
import { dateLocale } from '../i18n';

export type NodeKind = 'note' | 'topic' | 'tag' | 'person';
export type EdgeKind = 'link' | 'tag' | 'mention';

export interface GraphNode {
  /** Eindeutig über alle Arten: `doc:<id>`, `tag:<name>`, `person:<id>`. */
  key: string;
  kind: NodeKind;
  /** Dokument- bzw. Personen-ID oder der Tag. */
  ref: string;
  label: string;
  /** Ankerzeit einer Notiz; Themen, Tags und Personen haben keine. */
  at: number | null;
  /** Anzahl der Verbindungen im gezeigten Graphen. */
  degree: number;
}

export interface GraphEdge {
  source: string;
  target: string;
  kind: EdgeKind;
}

export interface Graph {
  nodes: GraphNode[];
  edges: GraphEdge[];
}

export interface GraphOptions {
  tags: boolean;
  people: boolean;
  topics: boolean;
  /** Dokumente ohne jede Verbindung zeigen. */
  orphans: boolean;
}

export const DEFAULT_OPTIONS: GraphOptions = { tags: true, people: true, topics: true, orphans: true };

export const docKey = (id: string) => `doc:${id}`;
export const tagKey = (tag: string) => `tag:${tag}`;
export const personKey = (id: string) => `person:${id}`;

function docNode(m: DocumentMeta): GraphNode {
  const topic = m.kind === 'topic';
  return { key: docKey(m.id), kind: topic ? 'topic' : 'note', ref: m.id, label: documentLabel(m), at: topic ? null : m.anchorAt, degree: 0 };
}

/** Alle Knoten und Kanten nach den Optionen (Tags, Personen, Themen, Dokumente ohne Verbindung). */
export function buildGraph(data: GraphData, options: GraphOptions = DEFAULT_OPTIONS): Graph {
  const nodes = new Map<string, GraphNode>();
  for (const m of data.documents) {
    if (m.kind === 'topic' && !options.topics) continue;
    nodes.set(docKey(m.id), docNode(m));
  }
  const edges: GraphEdge[] = [];
  const add = (source: string, target: string, kind: EdgeKind) => {
    if (!nodes.has(source) || !nodes.has(target) || source === target) return;
    edges.push({ source, target, kind });
  };
  // Ein Link in beide Richtungen ist eine Verbindung.
  const seen = new Set<string>();
  for (const [from, to] of data.links) {
    const a = docKey(from);
    const b = docKey(to);
    const pair = a < b ? `${a}|${b}` : `${b}|${a}`;
    if (seen.has(pair)) continue;
    seen.add(pair);
    add(a, b, 'link');
  }
  if (options.tags) {
    for (const [doc, tag] of data.tags) {
      if (!nodes.has(docKey(doc))) continue;
      if (!nodes.has(tagKey(tag))) nodes.set(tagKey(tag), { key: tagKey(tag), kind: 'tag', ref: tag, label: `#${tag}`, at: null, degree: 0 });
      add(docKey(doc), tagKey(tag), 'tag');
    }
  }
  if (options.people) {
    const names = new Map(data.people.map((p) => [p.id, p.displayName]));
    for (const [doc, person] of data.mentions) {
      const name = names.get(person);
      if (name === undefined || !nodes.has(docKey(doc))) continue;
      if (!nodes.has(personKey(person))) nodes.set(personKey(person), { key: personKey(person), kind: 'person', ref: person, label: name, at: null, degree: 0 });
      add(docKey(doc), personKey(person), 'mention');
    }
  }
  for (const e of edges) {
    nodes.get(e.source)!.degree++;
    nodes.get(e.target)!.degree++;
  }
  let list = [...nodes.values()];
  if (!options.orphans) list = list.filter((n) => n.degree > 0);
  return { nodes: list, edges };
}

/**
 * Umgebung eines Knotens bis zur Tiefe `depth` (Verbindungen in beide Richtungen, auch über Tags
 * und Personen). Höchstens `max` Knoten: je Ebene die zeitlich nächsten zuerst, damit ein Tag mit
 * vielen Notizen den Graphen nicht sprengt.
 */
export function neighborhood(graph: Graph, center: string, depth: number, max = 120): Graph {
  const byKey = new Map(graph.nodes.map((n) => [n.key, n]));
  const start = byKey.get(center);
  if (!start) return { nodes: [], edges: [] };
  const adjacent = new Map<string, string[]>();
  for (const e of graph.edges) {
    (adjacent.get(e.source) ?? adjacent.set(e.source, []).get(e.source)!).push(e.target);
    (adjacent.get(e.target) ?? adjacent.set(e.target, []).get(e.target)!).push(e.source);
  }
  const keep = new Set([center]);
  let frontier = [center];
  const distance = (n: GraphNode) => (n.at === null || start.at === null ? Number.MAX_SAFE_INTEGER : Math.abs(n.at - start.at));
  for (let level = 0; level < depth && frontier.length && keep.size < max; level++) {
    const next = new Set<string>();
    for (const k of frontier) for (const o of adjacent.get(k) ?? []) if (!keep.has(o)) next.add(o);
    const ordered = [...next].map((k) => byKey.get(k)!).sort((a, b) => distance(a) - distance(b) || a.label.localeCompare(b.label));
    frontier = [];
    for (const n of ordered) {
      if (keep.size >= max) break;
      keep.add(n.key);
      frontier.push(n.key);
    }
  }
  const edges = graph.edges.filter((e) => keep.has(e.source) && keep.has(e.target));
  const degree = new Map<string, number>();
  for (const e of edges) {
    degree.set(e.source, (degree.get(e.source) ?? 0) + 1);
    degree.set(e.target, (degree.get(e.target) ?? 0) + 1);
  }
  const nodes = graph.nodes.filter((n) => keep.has(n.key)).map((n) => ({ ...n, degree: degree.get(n.key) ?? 0 }));
  return { nodes, edges };
}

/** Knoten, deren Beschriftung `query` enthält (ohne Groß-/Kleinschreibung; `#` sucht Tags). */
export function matching(graph: Graph, query: string): GraphNode[] {
  const q = query.trim().toLowerCase();
  if (!q) return [];
  return graph.nodes.filter((n) => n.label.toLowerCase().includes(q));
}

export interface TimeTick {
  at: number;
  label: string;
}

/** Markierungen für die Zeitachse zwischen `from` und `to`: Jahre, Monate oder Tage, je nach Spanne. */
export function timeTicks(from: number, to: number): TimeTick[] {
  if (!(to > from)) return [];
  const span = to - from;
  const DAY = 86_400_000;
  const locale = dateLocale();
  const ticks: TimeTick[] = [];
  const d = new Date(from);
  if (span > 3 * 365 * DAY) {
    for (let y = d.getFullYear() + 1; new Date(y, 0, 1).getTime() <= to; y++) ticks.push({ at: new Date(y, 0, 1).getTime(), label: String(y) });
  } else if (span > 60 * DAY) {
    const step = span > 18 * 30 * DAY ? 3 : 1;
    for (let m = d.getMonth() + 1, y = d.getFullYear(); ; m++) {
      const at = new Date(y, m, 1).getTime();
      if (at > to) break;
      const date = new Date(at);
      if (date.getMonth() % step !== 0) continue;
      ticks.push({ at, label: date.toLocaleDateString(locale, { month: 'short', year: date.getMonth() === 0 || !ticks.length ? 'numeric' : undefined }) });
    }
  } else {
    const step = span > 14 * DAY ? 7 : 1;
    for (let day = 1; ; day += step) {
      const at = new Date(d.getFullYear(), d.getMonth(), d.getDate() + day).getTime();
      if (at > to) break;
      ticks.push({ at, label: new Date(at).toLocaleDateString(locale, { day: 'numeric', month: 'short' }) });
    }
  }
  return ticks;
}
