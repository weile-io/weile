import { useEffect, useMemo, useState } from 'react';
import type { GraphData, WeileApi } from '../api/types';
import { buildGraph, docKey, neighborhood, type GraphNode } from '../lib/graph';
import { GraphCanvas } from './GraphCanvas';
import { t } from '../i18n';

export const LOCAL_GRAPH_SETTING = 'graphLocal';

interface LocalSettings {
  open: boolean;
  depth: 1 | 2;
  timeAxis: boolean;
}

const DEFAULTS: LocalSettings = { open: false, depth: 1, timeAxis: false };

interface Props {
  api: WeileApi;
  docId: string;
  /** Ändert sich nach Speichern, damit der Graph neu lädt. */
  refreshKey: number;
  onOpen: (id: string) => void;
  onOpenPerson: (id: string) => void;
  /** Großen Graphen öffnen, mit diesem Knoten hervorgehoben. */
  onOpenGraph?: (focus: string) => void;
  onError: (message: string) => void;
}

/** Lokaler Graph in der Seitenleiste: das Dokument und was damit verbunden ist (Tiefe 1 oder 2). */
export function LocalGraph({ api, docId, refreshKey, onOpen, onOpenPerson, onOpenGraph, onError }: Props) {
  const [settings, setSettings] = useState<LocalSettings | null>(null);
  const [data, setData] = useState<GraphData | null>(null);

  useEffect(() => {
    api.getSetting<Partial<LocalSettings>>(LOCAL_GRAPH_SETTING).then(
      (s) => setSettings({ ...DEFAULTS, ...(s && typeof s === 'object' ? s : {}) }),
      () => setSettings(DEFAULTS),
    );
  }, [api]);

  const isOpen = settings?.open ?? false;
  useEffect(() => {
    if (!isOpen) return;
    let alive = true;
    api.graph().then(
      (d) => alive && setData(d),
      (e) => onError(t('Graph konnte nicht geladen werden: {e}', { e: String(e) })),
    );
    return () => {
      alive = false;
    };
  }, [api, docId, refreshKey, isOpen, onError]);

  const change = (patch: Partial<LocalSettings>) => {
    if (!settings) return;
    const next = { ...settings, ...patch };
    setSettings(next);
    api.setSetting(LOCAL_GRAPH_SETTING, next).catch(() => {});
  };

  const graph = useMemo(
    () => (data && settings ? neighborhood(buildGraph(data, { tags: true, people: true, topics: true, orphans: true }), docKey(docId), settings.depth) : null),
    [data, settings, docId],
  );

  if (!settings) return null;
  const open = (n: GraphNode) => {
    if (n.kind === 'person') onOpenPerson(n.ref);
    else if (n.kind === 'tag') onOpenGraph?.(n.key);
    else if (n.ref !== docId) onOpen(n.ref);
  };

  return (
    <section className="wl-localgraph">
      <div className="wl-sidebar__row">
        <h2 className="wl-sidebar__h">
          <button type="button" className="wl-localgraph__toggle" aria-expanded={settings.open} onClick={() => change({ open: !settings.open })}>
            <span className="wl-localgraph__chevron" aria-hidden="true">
              {settings.open ? '▾' : '▸'}
            </span>
            {t('Graph')}
          </button>
        </h2>
        {settings.open && (
          <span className="wl-localgraph__controls">
            <select className="wl-window-select" aria-label={t('Tiefe')} value={settings.depth} onChange={(e) => change({ depth: Number(e.target.value) === 2 ? 2 : 1 })}>
              <option value={1}>{t('Direkt verbunden')}</option>
              <option value={2}>{t('Zwei Schritte')}</option>
            </select>
            <label className="wl-localgraph__axis">
              <input type="checkbox" checked={settings.timeAxis} onChange={(e) => change({ timeAxis: e.target.checked })} />
              {t('Zeitachse')}
            </label>
          </span>
        )}
      </div>
      {settings.open && graph && graph.nodes.length <= 1 && (
        <p className="wl-hint">{t('Noch keine Verbindungen. Mit @ verlinken oder einen #Tag setzen.')}</p>
      )}
      {settings.open && graph && graph.nodes.length > 1 && (
        <>
          <GraphCanvas graph={graph} timeAxis={settings.timeAxis} center={docKey(docId)} onOpen={open} compact label={t('Lokaler Graph')} />
          {onOpenGraph && (
            <button type="button" className="wl-btn wl-btn--small wl-localgraph__more" onClick={() => onOpenGraph(docKey(docId))}>
              {t('Im großen Graphen zeigen')}
            </button>
          )}
        </>
      )}
    </section>
  );
}
