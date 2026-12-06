import { useCallback, useEffect, useRef, useState } from 'react';
import type { ContextApi, DocumentMeta } from './api/types';
import { CommandPalette, type Command } from './components/CommandPalette';
import { docLinkStore, documentLabel } from './editor/docLinkStore';
import { localTimeZone } from './lib/time';
import { DocumentView } from './views/DocumentView';
import { TimelineView } from './views/TimelineView';
import { TrashView } from './views/TrashView';

type Route = { view: 'timeline' } | { view: 'trash' } | { view: 'doc'; id: string; fresh?: boolean };

interface Notice {
  text: string;
  action?: { label: string; run: () => void };
}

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
  const [notice, setNotice] = useState<Notice | null>(null);
  const [palette, setPaletteState] = useState(false);
  // Fokus nach dem Schließen der Palette dorthin zurück, wo er beim Öffnen war (z. B. in den Editor).
  const opener = useRef<Element | null>(null);
  const setPalette = useCallback((next: boolean | ((open: boolean) => boolean)) => {
    setPaletteState((open) => {
      const value = typeof next === 'function' ? next(open) : next;
      if (value && !open) opener.current = document.activeElement;
      return value;
    });
  }, []);
  useEffect(() => {
    if (palette) return;
    const el = opener.current;
    opener.current = null;
    if (el instanceof HTMLElement && el.isConnected) el.focus();
  }, [palette]);
  // Erzwingt ein Neuladen der Ansicht (z. B. Timeline nach „Rückgängig“).
  const [reload, setReload] = useState(0);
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

  const runExport = useCallback(async () => {
    setNotice({ text: 'Exportiere …' });
    try {
      const { exportAll } = await import('./editor/exportAll');
      const path = await exportAll(api, now());
      setNotice({ text: `Exportiert (JSON mit Historie + Markdown) nach ${path}` });
    } catch (e) {
      setNotice(null);
      setError(`Export fehlgeschlagen: ${String(e)}`);
    }
  }, [api, now]);

  const onTrashed = useCallback(
    (m: DocumentMeta) => {
      go({ view: 'timeline' });
      setNotice({
        text: `„${documentLabel(m)}“ liegt jetzt im Papierkorb.`,
        action: {
          label: 'Rückgängig',
          run: () =>
            api.restore(m.id).then(
              () => {
                setNotice(null);
                setReload((r) => r + 1);
              },
              (e) => setError(`Wiederherstellen fehlgeschlagen: ${String(e)}`),
            ),
        },
      });
    },
    [api, go],
  );

  const commands: Command[] = [
    { id: 'new', label: 'Neues Dokument', hint: 'Strg/⌘ N', run: () => void create() },
    { id: 'timeline', label: 'Zur Timeline', hint: 'Esc', run: () => go({ view: 'timeline' }) },
    { id: 'trash', label: 'Papierkorb öffnen', run: () => go({ view: 'trash' }) },
    { id: 'export', label: 'Alles exportieren (JSON + Markdown)', run: () => void runExport() },
  ];

  // Strg/⌘ + K in der Capture-Phase, damit der Editor das Kürzel nicht vorher abfängt.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && !e.altKey && !e.shiftKey && e.key.toLowerCase() === 'k') {
        e.preventDefault();
        e.stopPropagation();
        setPalette((p) => !p);
      }
    };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, [setPalette]);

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
      } else if (e.key === 'Escape' && route.view !== 'timeline' && !palette && !isTyping(e.target)) {
        go({ view: 'timeline' });
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [create, back, forward, go, route.view, palette]);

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
        <button type="button" className="ctx-btn ctx-btn--quiet" onClick={() => setPalette(true)} title="Suchen und Befehle (Strg/⌘ + K)">
          Suchen … <kbd>Strg/⌘ K</kbd>
        </button>
        <button type="button" className="ctx-btn ctx-btn--quiet" aria-pressed={route.view === 'trash'} onClick={() => go({ view: 'trash' })}>
          Papierkorb
        </button>
        <button type="button" className="ctx-btn ctx-btn--quiet" onClick={() => void runExport()} title="Alle Dokumente als JSON (mit Historie) und Markdown exportieren">
          Exportieren
        </button>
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
      {notice && (
        <div className="ctx-notice ctx-notice--app" role="status">
          <span>{notice.text}</span>
          {notice.action && (
            <button type="button" className="ctx-btn" onClick={notice.action.run}>
              {notice.action.label}
            </button>
          )}
          <button type="button" className="ctx-btn ctx-btn--quiet" aria-label="Hinweis schließen" onClick={() => setNotice(null)}>
            ×
          </button>
        </div>
      )}
      {route.view === 'timeline' ? (
        <TimelineView key={`tl-${pos}-${reload}`} api={api} now={now} onOpen={(id) => go({ view: 'doc', id })} onCreate={(at) => void create(at)} onError={onError} />
      ) : route.view === 'trash' ? (
        <TrashView key={`trash-${pos}`} api={api} onError={onError} />
      ) : (
        <DocumentView
          key={route.id}
          api={api}
          id={route.id}
          now={now}
          theme={theme}
          autoFocus={route.fresh}
          onOpen={(docId) => go({ view: 'doc', id: docId })}
          onTrashed={onTrashed}
          onError={onError}
        />
      )}
      {palette && (
        <CommandPalette api={api} commands={commands} onOpenDocument={(id) => go({ view: 'doc', id })} onClose={() => setPalette(false)} onError={onError} />
      )}
    </div>
  );
}
