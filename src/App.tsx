import { useCallback, useEffect, useState } from 'react';
import type { ContextApi } from './api/types';
import { docLinkStore } from './editor/docLinkStore';
import { localTimeZone } from './lib/time';
import { DocumentView } from './views/DocumentView';
import { TimelineView } from './views/TimelineView';

type Route = { view: 'timeline' } | { view: 'doc'; id: string; fresh?: boolean };

function useColorScheme(): 'light' | 'dark' {
  const query = '(prefers-color-scheme: dark)';
  const get = () => (window.matchMedia?.(query).matches ? 'dark' : 'light');
  const [scheme, setScheme] = useState<'light' | 'dark'>(get);
  useEffect(() => {
    const mq = window.matchMedia?.(query);
    if (!mq) return;
    const on = () => setScheme(get());
    mq.addEventListener('change', on);
    return () => mq.removeEventListener('change', on);
  }, []);
  return scheme;
}

const isTyping = (t: EventTarget | null) =>
  t instanceof HTMLElement && (t.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(t.tagName));

interface Props {
  api: ContextApi;
  now?: () => number;
}

export function App({ api, now = Date.now }: Props) {
  const theme = useColorScheme();
  // Verlauf wie im Browser: back/forward-Stapel.
  const [stack, setStack] = useState<Route[]>([{ view: 'timeline' }]);
  const [pos, setPos] = useState(0);
  const [error, setError] = useState<string | null>(null);
  const route = stack[pos];

  const go = useCallback(
    (r: Route) => {
      setStack((s) => [...s.slice(0, pos + 1), r]);
      setPos((p) => p + 1);
    },
    [pos],
  );
  const back = useCallback(() => setPos((p) => Math.max(0, p - 1)), []);
  const forward = useCallback(() => setPos((p) => Math.min(stack.length - 1, p + 1)), [stack.length]);
  const onError = useCallback((m: string) => setError(m), []);

  const create = useCallback(
    async (anchorAt?: number) => {
      try {
        const m = await api.createDocument(localTimeZone(), anchorAt);
        go({ view: 'doc', id: m.id, fresh: true });
      } catch (e) {
        setError(`Dokument konnte nicht angelegt werden: ${String(e)}`);
      }
    },
    [api, go],
  );

  useEffect(() => {
    docLinkStore.setOpenHandler((id) => go({ view: 'doc', id }));
    docLinkStore.setLoader((id) => api.getDocument(id));
  }, [api, go]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const mod = e.metaKey || e.ctrlKey;
      if (mod && e.key.toLowerCase() === 'n') {
        e.preventDefault();
        void create();
      } else if (mod && e.key === '[') {
        e.preventDefault();
        back();
      } else if (mod && e.key === ']') {
        e.preventDefault();
        forward();
      } else if (e.key === 'Escape' && route.view === 'doc' && !isTyping(e.target)) {
        go({ view: 'timeline' });
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [create, back, forward, go, route.view]);

  return (
    <div className={`ctx-app ctx-app--${theme}`}>
      <header className="ctx-topbar">
        {route.view === 'doc' && (
          <button type="button" className="ctx-btn" onClick={() => go({ view: 'timeline' })} aria-label="Zurück zur Timeline">
            ← Timeline
          </button>
        )}
        <span className="ctx-brand">context</span>
        <span className="ctx-spacer" />
        <button type="button" className="ctx-btn ctx-btn--primary" onClick={() => void create()} title="Neues Dokument (Strg/⌘ + N)">
          + Neu
        </button>
      </header>
      {error && (
        <div className="ctx-error" role="alert">
          <span>{error}</span>
          <button type="button" className="ctx-btn" onClick={() => setError(null)}>
            Schließen
          </button>
        </div>
      )}
      {route.view === 'timeline' ? (
        <TimelineView api={api} now={now} onOpen={(id) => go({ view: 'doc', id })} onCreate={(at) => void create(at)} onError={onError} />
      ) : (
        <DocumentView key={route.id} api={api} id={route.id} now={now} theme={theme} autoFocus={route.fresh} onOpen={(docId) => go({ view: 'doc', id: docId })} onError={onError} />
      )}
    </div>
  );
}
