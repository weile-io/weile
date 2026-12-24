import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { WeileApi, MainRoute } from './api/types';
import { useColorScheme } from './App';
import { keptText } from './components/CopyUnsaved';
import { Logo } from './components/Logo';
import { NoteBoundary } from './components/NoteBoundary';
import { docLinkStore, documentLabel, personStore, watchLabels } from './editor/docLinkStore';
import { AppFrame, Quitting } from './components/Quitting';
import { ReturnFocus } from './components/SyncPairing';
import { CloseUnsaved } from './components/UnsavedQuestion';
import { LibraryReplaced } from './components/LibraryReplaced';
import { useAttachmentHost } from './lib/attachmentState';
import { useLibraryReplaced } from './lib/libraryReplaced';
import { anythingOpen, flushAll, unsavedTexts } from './lib/pendingSaves';
import { documentNotFound } from './lib/questions';
import { ANSWER_MS, answerQuit, isQuitKey, isQuitting, keepSaving, useQuitQuestion, useQuitting } from './lib/quit';
import { t, useLang } from './i18n';
import { DocumentView } from './views/DocumentView';

interface Props {
  api: WeileApi;
  id: string;
  now?: () => number;
  /** Fenster schließen (Desktop: `getCurrentWindow().close()`). */
  onClose: () => void;
  /** Meldet sich für „Fenster wird geschlossen“ an; gibt die Abmeldung zurück. Liefert der Handler `false`, bleibt es offen. */
  onCloseRequested?: (handler: () => Promise<boolean>) => () => void;
}

/**
 * Eine Notiz in einem eigenen Fenster. Links und Personen öffnen im Hauptfenster; Änderungen
 * melden sich dort, damit Timeline & Co. neu laden.
 */
export function DocWindow({ api: base, id, now = Date.now, onClose, onCloseRequested }: Props) {
  const theme = useColorScheme();
  useLang();
  useAttachmentHost(base);
  const [error, setError] = useState<string | null>(null);
  const [title, setTitle] = useState<string>('');
  const replaced = useLibraryReplaced(base);
  const [covered, setCovered] = useState(false);
  const quitting = useQuitting();
  const asksToQuit = useQuitQuestion() !== null;
  const [closing, setClosing] = useState(false);
  const [missing, setMissing] = useState(false);

  // Speichern meldet sich bei den anderen Fenstern; der Titel wird zum Fenstertitel.
  // Dieses Fenster hört die eigene Meldung mit; `echoes` zählt, wie viele noch kommen.
  const echoes = useRef(0);
  const isEcho = useCallback(() => echoes.current > 0 && !!echoes.current--, []);
  const api = useMemo<WeileApi>(() => {
    const tell = () => {
      echoes.current++;
      base.notifyDocumentsChanged(id).catch(() => echoes.current--);
    };
    const notify = <T,>(p: Promise<T>) => p.then((r) => (tell(), r));
    const own: Pick<WeileApi, 'saveDocument' | 'setAnchor' | 'setTitle'> = {
      saveDocument: (...args) => notify(base.saveDocument(...args)),
      setAnchor: (...args) => notify(base.setAnchor(...args)),
      setTitle: (...args) =>
        notify(base.setTitle(...args)).then((m) => {
          setTitle(documentLabel(m));
          return m;
        }),
    };
    return Object.assign(Object.create(base) as WeileApi, own);
  }, [base, id]);

  useEffect(() => {
    base.getDocument(id).then(
      (d) => setTitle(documentLabel(d)),
      // Ist sie endgültig gelöscht, sagt es die Ansicht darunter.
      (e) => documentNotFound(e) || setError(t('Notiz konnte nicht geladen werden: {e}', { e: String(e) })),
    );
  }, [base, id]);
  useEffect(() => {
    void base.setWindowTitle(title ? `${title} – Weile` : 'Weile');
  }, [base, title]);

  // Im Hauptfenster öffnen; `false`, wenn es das gerade nicht übernehmen kann.
  const inMain = useCallback(
    (route: MainRoute) =>
      base.showInMain(route).then(
        () => true,
        (e) => {
          setError(t('Im Hauptfenster lässt sich gerade nichts öffnen: {e}', { e: String(e) }));
          return false;
        },
      ),
    [base],
  );

  useEffect(() => watchLabels(base), [base]);
  // Links in der Notiz öffnen im Hauptfenster.
  useEffect(() => {
    docLinkStore.setOpenHandler((doc) => void inMain({ view: 'doc', id: doc }));
    docLinkStore.setLoader((doc) => base.getDocument(doc));
    personStore.setOpenHandler((person) => void inMain({ view: 'person', id: person }));
    personStore.setLoader((person) => base.getPerson(person));
  }, [base, inMain]);

  // Beim Schließen speichern; eine Notiz, die nie Inhalt hatte, verschwindet (wie im Hauptfenster). Geht das Speichern nicht
  // oder dauert es zu lange, wird gefragt.
  const anyway = useRef(false);
  const asking = useRef(false);
  asking.current = asksToQuit;
  useEffect(
    () =>
      onCloseRequested?.(async () => {
        if (anyway.current) return true;
        // Hier steht die Frage zum Beenden: Schließen heißt dann „Abbrechen“.
        if (asking.current) {
          void base.cancelQuit().catch((e) => console.error('Beenden:', e));
          return false;
        }
        await Promise.race([flushAll(), new Promise((r) => setTimeout(r, ANSWER_MS))]);
        if (moving.current) return true; // wandert ins Hauptfenster, nicht verwerfen
        if (anythingOpen()) {
          if (!isQuitting()) setClosing(true); // sonst fragt das Beenden
          return false;
        }
        try {
          if (await base.discardIfEmpty(id)) await base.notifyDocumentsChanged(id);
        } catch {
          // nicht verworfen ist kein Fehler für den Nutzer
        }
        return true;
      }),
    [base, id, onCloseRequested],
  );
  useEffect(() => {
    if (quitting) setClosing(false);
  }, [quitting]);

  useEffect(() => answerQuit(base), [base]);
  // Strg/⌘+Q auch hier. (Unter macOS kommt es über das App-Menü.)
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!isQuitKey(e)) return;
      e.preventDefault();
      e.stopPropagation();
      base.requestQuit().catch((err) => setError(t('Beenden fehlgeschlagen: {e}', { e: String(err) })));
    };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, [base]);

  const moving = useRef(false);
  const toMain = useCallback(async () => {
    moving.current = true;
    await flushAll();
    if (unsavedTexts().length) {
      moving.current = false;
      return setError(keptText(true)); // mit dem Fenster wäre der Text weg
    }
    if (await inMain({ view: 'doc', id, moved: true })) onClose();
    else moving.current = false; // die Notiz bleibt hier offen
  }, [inMain, id, onClose]);

  return (
    <>
      <AppFrame className={`wl-app wl-app--${theme} wl-docwindow`} inert={covered || closing}>
        <header className="wl-topbar">
          <span className="wl-brand">
            <Logo size={22} />
          </span>
          <span className="wl-docwindow__title">{title}</span>
          <span className="wl-spacer" />
          {!missing && (
            <button type="button" className="wl-btn wl-btn--quiet" onClick={() => void toMain()}>
              {t('Im Hauptfenster öffnen')}
            </button>
          )}
        </header>
        {error && (
          <div className="wl-error" role="alert">
            <span>{error}</span>
            <button type="button" className="wl-btn" onClick={() => setError(null)}>
              {t('Schließen')}
            </button>
          </div>
        )}
        <NoteBoundary onClose={onClose}>
          <DocumentView
            api={api}
            id={id}
            now={now}
            theme={theme}
            onOpen={(doc) => void inMain({ view: 'doc', id: doc })}
            onOpenPerson={(person) => void inMain({ view: 'person', id: person })}
            onTrashed={() => {
              void base.notifyDocumentsChanged(id);
              onClose();
            }}
            onError={setError}
            onOpenWindow={(doc) => void base.openDocWindow(doc).catch((e) => setError(t('Fenster konnte nicht geöffnet werden: {e}', { e: String(e) })))}
            inNoteWindow
            onClose={onClose}
            isEcho={isEcho}
            onCover={setCovered}
            onMissing={setMissing}
          />
        </NoteBoundary>
        {replaced && <LibraryReplaced reload={() => window.location.reload()} />}
      </AppFrame>
      {closing && <ReturnFocus />}
      {closing && (
        <CloseUnsaved
          onAnyway={() => {
            anyway.current = true;
            onClose();
          }}
          onCancel={() => {
            setClosing(false);
            keepSaving();
          }}
        />
      )}
      <Quitting api={base} />
    </>
  );
}
