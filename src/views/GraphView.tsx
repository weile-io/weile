import { useEffect, useMemo, useState } from 'react';
import type { GraphData, WeileApi } from '../api/types';
import { GraphCanvas } from '../components/GraphCanvas';
import { buildGraph, DEFAULT_OPTIONS, matching, type GraphNode, type GraphOptions } from '../lib/graph';
import { t, tn } from '../i18n';

export const GRAPH_SETTING = 'graphView';

export interface GraphSettings extends GraphOptions {
  timeAxis: boolean;
}

export const DEFAULT_GRAPH_SETTINGS: GraphSettings = { ...DEFAULT_OPTIONS, timeAxis: false };

interface Props {
  api: WeileApi;
  /** Knoten (z. B. `doc:<id>`), der mit seinen Nachbarn hervorgehoben wird. */
  focus?: string;
  onOpenDocument: (id: string) => void;
  onOpenPerson: (id: string) => void;
  onError: (message: string) => void;
}

const KINDS: { kind: GraphNode['kind']; label: string }[] = [
  { kind: 'note', label: 'Notiz' },
  { kind: 'topic', label: 'Thema' },
  { kind: 'tag', label: 'Tag' },
  { kind: 'person', label: 'Person' },
];

/** Legende: Form und Farbe je Art (wie im Graphen). */
export function GraphLegend() {
  return (
    <ul className="wl-graph-legend" aria-label={t('Legende')}>
      {KINDS.map((k) => (
        <li key={k.kind}>
          <span className={`wl-graph-legend__mark wl-graph-legend__mark--${k.kind}`} aria-hidden="true" />
          {t(k.label)}
        </li>
      ))}
      <li>
        <span className="wl-graph-legend__line" aria-hidden="true" />
        {t('Link')}
      </li>
      <li>
        <span className="wl-graph-legend__line wl-graph-legend__line--dashed" aria-hidden="true" />
        {t('Tag oder Erwähnung')}
      </li>
    </ul>
  );
}

/** Alle Notizen, Themen, Tags und Personen mit ihren Verbindungen (wie die Graphansicht in Obsidian). */
export function GraphView({ api, focus, onOpenDocument, onOpenPerson, onError }: Props) {
  const [data, setData] = useState<GraphData | null>(null);
  const [settings, setSettings] = useState<GraphSettings>(DEFAULT_GRAPH_SETTINGS);
  const [query, setQuery] = useState('');
  const [selected, setSelected] = useState<string | null>(focus ?? null);

  useEffect(() => {
    let alive = true;
    api.getSetting<Partial<GraphSettings>>(GRAPH_SETTING).then(
      (s) => alive && s && typeof s === 'object' && setSettings({ ...DEFAULT_GRAPH_SETTINGS, ...s }),
      () => {},
    );
    api.graph().then(
      (d) => alive && setData(d),
      (e) => onError(t('Graph konnte nicht geladen werden: {e}', { e: String(e) })),
    );
    return () => {
      alive = false;
    };
  }, [api, onError]);

  const change = (patch: Partial<GraphSettings>) => {
    const next = { ...settings, ...patch };
    setSettings(next);
    api.setSetting(GRAPH_SETTING, next).catch(() => {});
  };

  const graph = useMemo(() => (data ? buildGraph(data, settings) : null), [data, settings]);
  const matches = useMemo(() => (graph ? matching(graph, query) : []), [graph, query]);
  const highlight = useMemo(() => {
    if (!graph) return undefined;
    if (selected && graph.nodes.some((n) => n.key === selected)) {
      const keys = new Set([selected]);
      for (const e of graph.edges) {
        if (e.source === selected) keys.add(e.target);
        if (e.target === selected) keys.add(e.source);
      }
      return keys;
    }
    return query.trim() ? new Set(matches.map((n) => n.key)) : undefined;
  }, [graph, selected, query, matches]);

  const open = (n: GraphNode) => {
    if (n.kind === 'note' || n.kind === 'topic') onOpenDocument(n.ref);
    else if (n.kind === 'person') onOpenPerson(n.ref);
    else setSelected((s) => (s === n.key ? null : n.key)); // Tag: seine Notizen hervorheben
  };

  const options: { key: keyof GraphSettings; label: string }[] = [
    { key: 'topics', label: 'Themen' },
    { key: 'tags', label: 'Tags' },
    { key: 'people', label: 'Personen' },
    { key: 'orphans', label: 'Ohne Verbindung' },
    { key: 'timeAxis', label: 'Zeitachse' },
  ];
  const selectedNode = selected ? graph?.nodes.find((n) => n.key === selected) : undefined;

  return (
    <main className="wl-graphview" aria-label={t('Graph')}>
      <div className="wl-graphview__bar">
        <input
          type="search"
          className="wl-input wl-graphview__search"
          placeholder={t('Im Graphen suchen …')}
          aria-label={t('Im Graphen suchen')}
          value={query}
          onChange={(e) => {
            setQuery(e.target.value);
            setSelected(null);
          }}
        />
        <fieldset className="wl-graphview__options">
          <legend className="wl-visually-hidden">{t('Anzeigen')}</legend>
          {options.map((o) => (
            <label key={o.key} className="wl-graphview__option">
              <input type="checkbox" checked={settings[o.key]} onChange={(e) => change({ [o.key]: e.target.checked })} />
              {t(o.label)}
            </label>
          ))}
        </fieldset>
        <GraphLegend />
      </div>
      {selectedNode && (
        <p className="wl-graphview__selected" role="status">
          {t('Hervorgehoben: {label} und seine Verbindungen', { label: selectedNode.label })}{' '}
          <button type="button" className="wl-btn wl-btn--small" onClick={() => setSelected(null)}>
            {t('Aufheben')}
          </button>
        </p>
      )}
      {query.trim() && (
        <section className="wl-graphview__results" aria-label={t('Treffer')}>
          <p className="wl-hint">{tn(matches.length, '1 Treffer', '{n} Treffer')}</p>
          <ul>
            {matches.slice(0, 20).map((n) => (
              <li key={n.key}>
                <button type="button" className="wl-btn wl-btn--small" onClick={() => open(n)}>
                  {n.label} <span className="wl-hint">({t(KINDS.find((k) => k.kind === n.kind)!.label)})</span>
                </button>
              </li>
            ))}
          </ul>
        </section>
      )}
      {graph && graph.nodes.length === 0 && <p className="wl-hint wl-graphview__empty">{t('Noch nichts zu zeigen.')}</p>}
      {graph && graph.nodes.length > 0 && (
        <GraphCanvas graph={graph} timeAxis={settings.timeAxis} highlight={highlight} center={selected ?? undefined} onOpen={open} label={t('Graph')} />
      )}
    </main>
  );
}
