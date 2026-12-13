import { useCallback, useEffect, useRef, useState } from 'react';
import type { CloseAnswer, ContextApi, DocumentMeta, Person } from './api/types';
import { CloseQuestion } from './components/CloseQuestion';
import { CommandPalette, type Command } from './components/CommandPalette';
import { Menu } from './components/Menu';
import { ShortcutHelp } from './components/ShortcutHelp';
import { docLinkStore, documentLabel, personStore } from './editor/docLinkStore';
import { isTyping, keyLabel } from './lib/keys';
import { flushAll } from './lib/pendingSaves';
import { localTimeZone } from './lib/time';
import { DocumentView } from './views/DocumentView';
import { exportVcards, PeopleView } from './views/PeopleView';
import { PersonView } from './views/PersonView';
import { TimelineView } from './views/TimelineView';
import { TrashView } from './views/TrashView';

type Route =
  | { view: 'timeline' }
  | { view: 'trash' }
  | { view: 'doc'; id: string; fresh?: boolean }
  | { view: 'people'; focusNew?: boolean }
  | { view: 'person'; id: string; fresh?: boolean };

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
  // Überlagerung (Palette oder Tastenkürzel-Hilfe). Beim Schließen kehrt der Fokus dorthin zurück,
  // wo er beim Öffnen war (z. B. in den Editor).
  const [overlay, setOverlayState] = useState<'palette' | 'help' | null>(null);
  const opener = useRef<Element | null>(null);
  const toggleOverlay = useCallback((which: 'palette' | 'help' | null) => {
    setOverlayState((cur) => {
      const next = which === null || cur === which ? null : which;
      if (next && !cur) opener.current = document.activeElement;
      return next;
    });
  }, []);
  const palette = overlay === 'palette';
  useEffect(() => {
    if (overlay) return;
    const el = opener.current;
    opener.current = null;
    if (el instanceof HTMLElement && el.isConnected) el.focus();
  }, [overlay]);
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

  const runVcardExport = useCallback(async () => {
    try {
      const { path, count } = await exportVcards(api, now());
      setNotice({ text: count ? `${count === 1 ? '1 Person' : `${count} Personen`} als vCard exportiert nach ${path}` : 'Keine Personen zum Exportieren.' });
    } catch (e) {
      setError(`vCard-Export fehlgeschlagen: ${String(e)}`);
    }
  }, [api, now]);

  const onPersonTrashed = useCallback(
    (p: Person) => {
      go({ view: 'people' });
      setNotice({
        text: `„${p.displayName}“ liegt jetzt im Papierkorb.`,
        action: {
          label: 'Rückgängig',
          run: () =>
            api.restorePerson(p.id).then(
              (r) => {
                personStore.remember([r]);
                setNotice(null);
                setReload((n) => n + 1);
              },
              (e) => setError(`Wiederherstellen fehlgeschlagen: ${String(e)}`),
            ),
        },
      });
    },
    [api, go],
  );

  // Desktop: Schließen versteckt das Fenster (abschaltbar), Beenden speichert vorher alles.
  const [desktop, setDesktop] = useState(false);
  const [asking, setAsking] = useState(false);
  useEffect(() => {
    let alive = true;
    api.backgroundStatus().then(
      (s) => alive && setDesktop(s !== null),
      () => {},
    );
    return () => {
      alive = false;
    };
  }, [api]);
  useEffect(() => {
    const offs = [
      api.onBackgroundAsk(() => {
        toggleOverlay(null);
        setAsking(true);
      }),
      api.onWindowHidden(() => {
        setAsking(false);
        void flushAll();
      }),
      api.onQuitRequested(() => {
        void flushAll().finally(() => api.quitApp());
      }),
    ];
    return () => offs.forEach((off) => off());
  }, [api, toggleOverlay]);
  const quit = useCallback(() => {
    api.requestQuit().catch((e) => setError(`Beenden fehlgeschlagen: ${String(e)}`));
  }, [api]);
  const answerClose = useCallback(
    (choice: CloseAnswer) => {
      setAsking(false);
      api.answerClose(choice).catch((e) => setError(`Einstellung nicht gespeichert: ${String(e)}`));
    },
    [api],
  );

  const commands: Command[] = [
    { id: 'new', label: 'Neues Dokument', hint: keyLabel('Mod+N'), run: () => void create() },
    { id: 'timeline', label: 'Zur Timeline', hint: 'Esc', run: () => go({ view: 'timeline' }) },
    { id: 'people', label: 'Personen öffnen', run: () => go({ view: 'people' }) },
    { id: 'new-person', label: 'Neue Person', run: () => go({ view: 'people', focusNew: true }) },
    { id: 'trash', label: 'Papierkorb öffnen', run: () => go({ view: 'trash' }) },
    { id: 'export', label: 'Alles exportieren (JSON + Markdown + vCard)', run: () => void runExport() },
    { id: 'export-vcard', label: 'Personen als vCard exportieren', run: () => void runVcardExport() },
    { id: 'help', label: 'Tastenkürzel anzeigen', hint: keyLabel('Mod+/'), run: () => toggleOverlay('help') },
    ...(desktop ? [{ id: 'quit', label: 'context beenden', hint: keyLabel('Mod+Q'), run: quit }] : []),
  ];

  // Strg/⌘ + K, Strg/⌘ + / und Strg/⌘ + Q in der Capture-Phase, damit der Editor sie nicht
  // vorher abfängt. (Unter macOS kommt ⌘Q über das App-Menü, siehe background.rs.)
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!(e.metaKey || e.ctrlKey) || e.altKey || e.shiftKey) return;
      if (desktop && e.key.toLowerCase() === 'q') {
        e.preventDefault();
        e.stopPropagation();
        quit();
        return;
      }
      const which = e.key.toLowerCase() === 'k' ? 'palette' : e.key === '/' ? 'help' : null;
      if (!which) return;
      e.preventDefault();
      e.stopPropagation();
      toggleOverlay(which);
    };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, [toggleOverlay, desktop, quit]);

  // Systemweite Schnellnotiz: Dokument zum Zeitpunkt des Tastendrucks, Cursor im Editor.
  const createRef = useRef(create);
  useEffect(() => {
    createRef.current = create;
  }, [create]);
  useEffect(
    () =>
      api.onQuickNote((at) => {
        toggleOverlay(null);
        void createRef.current(at);
      }),
    [api, toggleOverlay],
  );

  useEffect(() => {
    docLinkStore.setOpenHandler((id) => go({ view: 'doc', id }));
    docLinkStore.setLoader((id) => api.getDocument(id));
    personStore.setOpenHandler((id) => go({ view: 'person', id }));
    personStore.setLoader((id) => api.getPerson(id));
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
      } else if (e.key === 'Escape' && route.view !== 'timeline' && !overlay && !isTyping(e.target)) {
        go({ view: 'timeline' });
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [create, back, forward, go, route.view, overlay]);

  return (
    <div className={`ctx-app ctx-app--${theme}`}>
      <header className="ctx-topbar">
        <span className="ctx-brand">context</span>
        <nav className="ctx-nav" aria-label="Bereiche">
          <button
            type="button"
            className="ctx-nav__item"
            aria-current={route.view === 'timeline' || route.view === 'doc' ? 'page' : undefined}
            title="Timeline (Esc)"
            onClick={() => go({ view: 'timeline' })}
          >
            Timeline
          </button>
          <button
            type="button"
            className="ctx-nav__item"
            aria-current={route.view === 'people' || route.view === 'person' ? 'page' : undefined}
            onClick={() => go({ view: 'people' })}
          >
            Personen
          </button>
          {route.view === 'trash' && (
            <span className="ctx-nav__item" aria-current="page">
              Papierkorb
            </span>
          )}
        </nav>
        <span className="ctx-spacer" />
        {/* Auf der Timeline gibt es ein eigenes Suchfeld; die Palette bleibt dort über Strg/⌘ + K erreichbar. */}
        {route.view !== 'timeline' && (
          <button type="button" className="ctx-btn ctx-btn--quiet" onClick={() => toggleOverlay('palette')} title={`Suchen und Befehle (${keyLabel('Mod+K')})`}>
            Suchen … <kbd>{keyLabel('Mod+K')}</kbd>
          </button>
        )}
        <Menu
          label="Weitere Aktionen"
          items={[
            { label: 'Papierkorb', run: () => go({ view: 'trash' }) },
            { label: 'Alles exportieren', run: () => void runExport() },
            { label: 'Tastenkürzel und Einstellungen', hint: keyLabel('Mod+/'), run: () => toggleOverlay('help') },
          ]}
        />
        <button type="button" className="ctx-btn ctx-btn--primary" onClick={() => void create()} title={`Neues Dokument (${keyLabel('Mod+N')})`}>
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
      ) : route.view === 'people' ? (
        <PeopleView
          key={`people-${pos}-${reload}`}
          api={api}
          now={now}
          focusNew={route.focusNew}
          onOpen={(id, fresh) => go({ view: 'person', id, fresh })}
          onError={onError}
        />
      ) : route.view === 'person' ? (
        <PersonView
          key={`person-${route.id}-${reload}`}
          api={api}
          id={route.id}
          autoFocus={route.fresh}
          onOpenDocument={(docId) => go({ view: 'doc', id: docId })}
          onTrashed={onPersonTrashed}
          onError={onError}
        />
      ) : (
        <DocumentView
          key={route.id}
          api={api}
          id={route.id}
          now={now}
          theme={theme}
          autoFocus={route.fresh}
          onOpen={(docId) => go({ view: 'doc', id: docId })}
          onOpenPerson={(personId) => go({ view: 'person', id: personId })}
          onTrashed={onTrashed}
          onError={onError}
        />
      )}
      {palette && (
        <CommandPalette
          api={api}
          commands={commands}
          onOpenDocument={(id) => go({ view: 'doc', id })}
          onOpenPerson={(id) => go({ view: 'person', id })}
          onClose={() => toggleOverlay(null)}
          onError={onError}
        />
      )}
      {overlay === 'help' && <ShortcutHelp api={api} onClose={() => toggleOverlay(null)} />}
      {asking && <CloseQuestion onAnswer={answerClose} />}
    </div>
  );
}
