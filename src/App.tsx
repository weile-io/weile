import { useCallback, useEffect, useRef, useState } from 'react';
import type { CloseAnswer, WeileApi, DocumentKind, DocumentMeta, MainRoute, Person, SyncObject, SyncPeerView } from './api/types';
import { AppFrame, Quitting } from './components/Quitting';
import { CloseQuestion } from './components/CloseQuestion';
import { CommandPalette, type Command } from './components/CommandPalette';
import { QuickTaskDialog, type QuickTaskCreated } from './components/QuickTaskDialog';
import { Logo } from './components/Logo';
import { Menu } from './components/Menu';
import { NoteBoundary } from './components/NoteBoundary';
import { LibraryReplaced } from './components/LibraryReplaced';
import { ShortcutHelp } from './components/ShortcutHelp';
import { SyncBadge } from './components/SyncBadge';
import { JoinedNotice, SyncConnect, SyncProgress, useJoined } from './components/SyncConnect';
import { FloatingNotice } from './components/FloatingNotice';
import { useQuestionNotices } from './components/PurgeQuestions';
import { useRestored } from './components/RestoredNotice';
import { ReturnFocus, SyncPairing } from './components/SyncPairing';
import { docLinkStore, documentLabel, personStore, watchLabels } from './editor/docLinkStore';
import { useKept } from './lib/afterReload';
import { useAttachmentHost } from './lib/attachmentState';
import { useLinkHost } from './lib/webLinks';
import { useSync } from './lib/sync';
import type { ListPlace } from './lib/useListPlace';
import { isTyping, keyLabel } from './lib/keys';
import { useLibraryReplaced } from './lib/libraryReplaced';
import { isTrashed, NOT_FOUND } from './lib/questions';
import { flushAll, trackSave } from './lib/pendingSaves';
import { answerQuit, isQuitKey, isQuitting, useQuitCancelled } from './lib/quit';
import { anchorFromFiles, attachmentBlock, hasFiles } from './lib/attachments';
import { localTimeZone, parseDay } from './lib/time';
import { t, tn, useLang } from './i18n';
import { DocumentView } from './views/DocumentView';
import { exportVcards, PeopleView } from './views/PeopleView';
import { PersonView } from './views/PersonView';
import { TasksView } from './views/TasksView';
import { TimelineView, type TimelinePlace } from './views/TimelineView';
import { TrashView } from './views/TrashView';
import { LibraryView } from './views/LibraryView';
import { BackupSettings, RESTORED } from './components/BackupSettings';
import { SettingsView, type SettingsJump } from './views/SettingsView';
import { SyncView } from './views/SyncView';
import { AboutView } from './views/AboutView';
import { LinksView } from './views/LinksView';
import { TopicsView } from './views/TopicsView';
import { GraphView } from './views/GraphView';

type Route =
  | { view: 'timeline'; at?: number }
  | { view: 'tasks' }
  | { view: 'topics'; focusNew?: boolean }
  | { view: 'links'; focusNew?: boolean }
  | { view: 'graph'; focus?: string }
  | { view: 'trash' }
  | { view: 'backups' }
  | { view: 'library' }
  | { view: 'sync' }
  | { view: 'settings'; jump?: SettingsJump }
  | { view: 'about' }
  | { view: 'doc'; id: string; fresh?: boolean; block?: string; side?: string }
  | { view: 'people'; focusNew?: boolean }
  | { view: 'person'; id: string; fresh?: boolean; field?: string };

interface Notice {
  text: string;
  action?: { label: string; run: () => void };
  /** „… liegt jetzt im Papierkorb“: gilt nur, solange das stimmt. */
  trashed?: SyncObject;
  /** Vom Koppeln oder Verbinden: gilt nur bis zum nächsten Versuch. */
  sync?: true;
  /** Name des Geräts, mit dem laut Meldung jetzt eine Verbindung besteht. */
  connected?: string;
}

export function useColorScheme(): 'light' | 'dark' {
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
  api: WeileApi;
  now?: () => number;
  /** Nach einem Beitritt oder dem Ersetzen der Bibliothek (Standard: Seite neu laden). */
  reload?: () => void;
}

const reloadPage = () => window.location.reload();

export function App({ api, now = Date.now, reload: reloadApp = reloadPage }: Props) {
  const theme = useColorScheme();
  useLang(); // Sprachwechsel (Einstellungen): alles neu rendern
  useAttachmentHost(api);
  useLinkHost(api);
  // Den Menüpunkt gibt es auch im Browser (mit Hinweis), aber nicht, wo die App Sync ausschließt.
  const { status: sync, load: loadSync } = useSync(api);
  const syncAvailable = sync === null || sync?.available === true;
  // Verlauf wie im Browser: back/forward-Stapel. Stapel und Position in *einem* Zustand, damit jede
  // Änderung beide aus demselben Stand berechnet. Getrennt konnte `go` mit einer veralteten
  // Position den Stapel kürzen, während die Position weiterzählte: Sie zeigte dann hinter das
  // Ende, `route` war `undefined` und die Oberfläche stürzte ab.
  const [history, setHistory] = useState<{ stack: Route[]; pos: number }>({
    stack: [{ view: 'timeline' }],
    pos: 0,
  });
  const { stack, pos } = history;
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<Notice | null>(null);
  // Verbinden mit einem anderen Gerät; `peer`: „Wieder verbinden …“.
  const [connectTo, setConnect] = useState<{ peer?: SyncPeerView } | null>(null);
  // Ohne Zustand gibt es keinen Dialog, also auch keine Sperre.
  const connect = sync ? connectTo : null;
  const [joined, forgetJoined] = useJoined();
  const [restored, forgetRestored] = useKept<true>(RESTORED);
  const replaced = useLibraryReplaced(api, sync?.generation);
  // Kopplung, die ein anderes Gerät begann (sonst zeigt sie der Dialog oben), oder nach einem Neuladen des
  // Fensters mitten in einer eigenen. `hidden`: Code, dem hier nur noch die Antwort von dort fehlt.
  const [hidden, setHidden] = useState<string | null>(null);
  const pairing = sync?.pairing && (sync.pairing.incoming || !connect) && sync.pairing.code !== hidden ? sync.pairing : null;
  const joining = !connect && !pairing ? (sync?.joining ?? null) : null;
  /**
   * Nichts unter dem Dialog ist zu bedienen, auch nicht über Tastenkürzel, Ziehen oder Ereignisse von außen.
   * Schließen und Beenden gehen weiter.
   */
  // „Auf zwei Geräten geändert“ gehört zur offenen Notiz oder Person, die Frage beim Einschalten des Mail-Eingangs zu den
  // Einstellungen; gesperrt ist alles darunter.
  const [deciding, setDeciding] = useState(false);
  const covered = connect !== null || pairing !== null || joining !== null || deciding;
  // Beim Beenden auch, aber ohne alles neu zu zeichnen (`AppFrame`).
  const coveredRef = useRef({
    dialog: covered,
    get current() {
      return this.dialog || isQuitting();
    },
  }).current;
  coveredRef.dialog = covered;
  const quitCancelled = useQuitCancelled();
  // Erst wenn auch der Zustand keinen Code mehr nennt: Das Ereignis vom Ende kommt vorher.
  const noCode = !sync?.pairing;
  useEffect(() => {
    if (noCode) setHidden(null);
  }, [noCode]);
  useEffect(
    () =>
      api.onSyncPairingEnded(({ name, result }) => {
        const it = { name };
        setNotice({
          sync: true,
          connected: result === 'paired' ? name : undefined,
          text: {
            paired: t('„{name}“ ist jetzt mit diesem Gerät verbunden.', it),
            declined: t('Abgebrochen. „{name}“ wurde nicht verbunden.', it),
            cancelled: t('Auf „{name}“ wurde abgebrochen. Es wurde nichts verbunden.', it),
            timed_out: t('„{name}“ wurde nicht verbunden: Der Code wurde nicht innerhalb von zwei Minuten auf beiden Geräten bestätigt.', it),
          }[result],
        });
      }),
    [api],
  );
  // Ein neuer Versuch, hier oder von einem anderen Gerät: Was über frühere dasteht, ist überholt.
  const newAttempt = () => {
    setNotice((n) => (n?.sync ? null : n));
    forgetJoined();
  };
  const attempt = useRef(newAttempt);
  attempt.current = newAttempt;
  const pairingCode = sync?.pairing?.code;
  useEffect(() => {
    if (pairingCode) attempt.current();
  }, [pairingCode]);
  // „… ist jetzt verbunden“ stimmt nicht mehr, wenn das Gerät wieder weg ist, etwa weil dort abgebrochen
  // wurde. Die Meldung kommt manchmal vor dem Eintrag in der Liste.
  const announced = notice?.connected;
  const listed = announced !== undefined && !!sync?.peers.some((p) => p.name === announced);
  const wasListed = useRef<string | null>(null);
  useEffect(() => {
    if (listed) wasListed.current = announced!;
    else if (announced !== undefined && wasListed.current === announced) setNotice(null);
    if (announced === undefined) wasListed.current = null;
  }, [announced, listed]);
  // Überlagerung (Palette oder Tastenkürzel-Hilfe). Beim Schließen kehrt der Fokus dorthin zurück,
  // wo er beim Öffnen war (z. B. in den Editor).
  const [overlay, setOverlayState] = useState<'palette' | 'help' | 'task' | null>(null);
  // Dialog „Neue Aufgabe“: Zeitpunkt des Öffnens (für eine neue Notiz) und vorbelegter Text.
  const [taskDialog, setTaskDialog] = useState<{ at: number; text: string }>({ at: 0, text: '' });
  const opener = useRef<Element | null>(null);
  const toggleOverlay = useCallback((which: 'palette' | 'help' | 'task' | null) => {
    setOverlayState((cur) => {
      const next = which === null || cur === which ? null : which;
      if (next && !cur) opener.current = document.activeElement;
      return next;
    });
  }, []);
  const palette = overlay === 'palette';
  const openTaskDialog = useCallback((at: number, text = '') => {
    setTaskDialog({ at, text });
    // Aus der Palette heraus bleibt der ursprüngliche Fokus (z. B. der Editor) das Rücksprungziel.
    if (!opener.current) opener.current = document.activeElement;
    setOverlayState('task');
  }, []);
  useEffect(() => {
    if (overlay) return;
    const el = opener.current;
    opener.current = null;
    if (el instanceof HTMLElement && el.isConnected) el.focus();
  }, [overlay]);
  // Erzwingt ein Neuladen der Ansicht (z. B. Timeline nach „Rückgängig“).
  const [reload, setReload] = useState(0);
  const route = stack[pos];
  // Art des geöffneten Dokuments (meldet DocumentView): bestimmt den aktiven Reiter und wohin „Schließen“ führt.
  const [openKind, setOpenKind] = useState<{ id: string; kind: DocumentKind } | null>(null);
  const openIsTopic = route.view === 'doc' && openKind?.id === route.id && openKind.kind === 'topic';

  const go = useCallback((r: Route) => {
    setHistory((h) => ({ stack: [...h.stack.slice(0, h.pos + 1), r], pos: h.pos + 1 }));
  }, []);
  // Hauptdokument wechseln; ein daneben offenes Dokument bleibt (außer es wird selbst geöffnet).
  const routeRef = useRef(route);
  routeRef.current = route;
  const openDoc = useCallback(
    (id: string, block?: string) => {
      const show = () => {
        const r = routeRef.current;
        const side = r.view === 'doc' && r.side !== id ? r.side : undefined;
        go({ view: 'doc', id, ...(side ? { side } : {}), ...(block ? { block } : {}) });
      };
      // Ist die Notiz schon in einem eigenen Fenster offen, dorthin (nie zwei Editoren auf einer Notiz).
      if (!api.windowsSupported) return show();
      api.focusDocWindow(id).then((inWindow) => inWindow || show(), show);
    },
    [go, api],
  );
  // Löschfragen: eine Meldung, wenn eine neue ankommt, und eine, wie sie ausging. Sie liegt unten über der Ansicht, damit
  // beim Schreiben nichts rückt.
  const [question, setQuestion] = useState<{ text: string; ask: boolean; passing: boolean } | null>(null);
  useEffect(() => {
    if (!question?.passing) return;
    const over = setTimeout(() => setQuestion(null), 8000);
    return () => clearTimeout(over);
  }, [question]);
  useQuestionNotices(api, sync, {
    isOpen: ({ kind, id }) => {
      const r = routeRef.current;
      return kind === 'person' ? r.view === 'person' && r.id === id : r.view === 'doc' && (r.id === id || r.side === id);
    },
    asking: () => question?.ask === true,
    tell: (text, ask, passing) => setQuestion(text === null ? null : { text, ask, passing }),
  });
  const restoredThere = useRestored(api, ({ kind, id }) => (kind === 'person' ? go({ view: 'person', id }) : openDoc(id)), setError);
  const dropRestored = restoredThere.drop;
  // Ein anderes Gerät hat den Mail-Eingang hier ausgeschaltet. Gilt, bis er hier wieder läuft.
  const [mailOff, setMailOff] = useState(false);
  useEffect(() => api.onMailTurnedOff(() => setMailOff(true)), [api]);
  useEffect(() => {
    if (!mailOff) return;
    let alive = true;
    const off = api.onMailInboxChanged(() => {
      api.mailInboxInfo().then(
        (i) => alive && i.config.enabled && setMailOff(false),
        () => {},
      );
    });
    return () => {
      alive = false;
      off();
    };
  }, [api, mailOff]);
  const openMailSettings = useCallback(() => {
    setMailOff(false);
    const to: Route = { view: 'settings', jump: { section: 'mail' } };
    // Schon offen: nur hinspringen. Als neuer Schritt im Verlauf ginge verloren, was dort gerade eingegeben ist.
    if (routeRef.current.view === 'settings') setHistory(({ stack, pos }) => ({ stack: stack.map((r, i) => (i === pos ? to : r)), pos }));
    else go(to);
  }, [go]);
  // „… liegt jetzt im Papierkorb. Rückgängig“: weg, sobald sie dort nicht mehr liegt.
  const inTrash = notice?.trashed;
  const checkTrashed = useCallback(() => {
    if (!inTrash) return;
    const drop = () => setNotice((n) => (n?.trashed === inTrash ? null : n));
    isTrashed(api, inTrash).then(
      (still) => still || drop(),
      (e) => NOT_FOUND.test(String(e)) && drop(),
    );
  }, [api, inTrash]);
  useEffect(() => {
    if (!inTrash) return;
    const offs = [
      api.onDocumentsChanged(checkTrashed),
      api.onSyncNotice(({ kind, object }) => {
        if (kind === 'restoredFromTrash' && object?.kind === inTrash.kind && object.id === inTrash.id) setNotice((n) => (n?.trashed === inTrash ? null : n));
      }),
    ];
    return () => offs.forEach((off) => off());
  }, [api, inTrash, checkTrashed]);
  // Wo man in der Timeline war (Suche und Stelle in der Liste), je Eintrag im Verlauf.
  const places = useRef(new WeakMap<Route, TimelinePlace>());
  // Dasselbe für Links, Themen und Personen (Suche, Filter und Stelle).
  const lists = useRef(new WeakMap<Route, ListPlace>());
  const listPlace = (r: Route) => ({ place: lists.current.get(r), onPlace: (p: ListPlace) => void lists.current.set(r, p) });
  /** Aus einer Notiz oder Ansicht heraus zur Timeline: dorthin, wo man in ihr zuletzt war. Der Reiter fängt oben an. */
  const toTimeline = useCallback(() => {
    const { stack, pos } = nav.current;
    const last = stack.slice(0, pos + 1).findLast((r) => r.view === 'timeline');
    const to: Route = { view: 'timeline' };
    const place = last && places.current.get(last);
    if (place) places.current.set(to, place);
    go(to);
  }, [go]);
  const nav = useRef({ stack, pos });
  nav.current = { stack, pos };
  /** Aus einem Thema zurück zur Themenliste, ebenso. */
  const toTopics = useCallback(() => {
    const { stack, pos } = nav.current;
    const last = stack.slice(0, pos + 1).findLast((r) => r.view === 'topics');
    const to: Route = { view: 'topics' };
    const place = last && lists.current.get(last);
    if (place) lists.current.set(to, place);
    go(to);
  }, [go]);
  // Was ins eigene Fenster wandert und hier nicht als „leer verlassen“ verworfen wird.
  const inWindow = useRef(new Set<string>());
  // Zurück und Vorwärts überspringen, was sein eigenes Fenster hat (nie zwei Editoren auf einer Notiz). Kommt danach nichts
  // mehr, holen sie dieses Fenster nach vorn. Schnelles Drücken: ein Schritt nach dem anderen.
  const stepping = useRef<Promise<void> | null>(null);
  const inTurn = useCallback((run: () => Promise<void>) => {
    const mine: Promise<void> = (stepping.current ?? Promise.resolve()).then(run).catch(() => {});
    stepping.current = mine;
    void mine.then(() => stepping.current === mine && (stepping.current = null));
    return mine;
  }, []);
  const showAt = useCallback((stack: Route[], pos: number) => {
    nav.current = { stack, pos }; // der nächste Schritt wartet nicht auf das Zeichnen
    setHistory(nav.current);
  }, []);
  /** Der nächste Eintrag im Verlauf, der hier zu zeigen ist; `skipped`: die erste Notiz, die ihr eigenes Fenster hat. */
  const nextHere = useCallback(
    async ({ stack, pos }: { stack: Route[]; pos: number }, by: 1 | -1) => {
      const elsewhere = (id: string) => api.docWindowOpen(id).catch(() => false);
      let skipped: string | null = null;
      for (let to = pos + by; stack[to]; to += by) {
        const r = stack[to];
        if (r.view === 'doc' && (await elsewhere(r.id))) {
          skipped ??= r.id;
          continue;
        }
        const alone = r.view === 'doc' && r.side && (await elsewhere(r.side));
        return { skipped, found: { stack: alone ? stack.map((x) => (x === r ? { ...r, side: undefined } : x)) : stack, pos: to } };
      }
      return { skipped, found: null };
    },
    [api],
  );
  const step = useCallback(
    (by: 1 | -1) => {
      const { stack: s, pos: p } = nav.current;
      if (!stepping.current && (!api.windowsSupported || s[p + by]?.view !== 'doc')) return void (s[p + by] && showAt(s, p + by));
      void inTurn(async () => {
        const from = nav.current;
        const { skipped, found } = await nextHere(from, by);
        if (nav.current.stack !== from.stack || nav.current.pos !== from.pos) return; // inzwischen woanders
        if (found) showAt(found.stack, found.pos);
        else if (skipped) await api.focusDocWindow(skipped);
      });
    },
    [api, inTurn, nextHere, showAt],
  );
  // Diese Notiz hat jetzt ihr eigenes Fenster: Hier steht sie nicht mehr, weder allein noch neben einer anderen. Was davor
  // kam, wird gezeigt wie bei „Zurück“, sonst die Zeitleiste.
  const giveToWindow = useCallback(
    (id: string) =>
      inTurn(async () => {
        for (;;) {
          const from = nav.current;
          const { stack, pos } = from;
          const r = stack[pos];
          if (r.view !== 'doc' || (r.id !== id && r.side !== id)) return void inWindow.current.delete(id);
          inWindow.current.add(id);
          const on = (next: Route) => showAt([...stack.slice(0, pos + 1), next], pos + 1);
          if (r.id !== id) return on({ view: 'doc', id: r.id });
          const { found } = await nextHere(from, -1);
          if (nav.current.stack !== stack || nav.current.pos !== pos) continue; // inzwischen woanders
          return found ? showAt(found.stack, found.pos) : on({ view: 'timeline' });
        }
      }),
    [inTurn, nextHere, showAt],
  );
  // Notiz in ein eigenes Fenster verschieben: erst speichern, dann Fenster öffnen, hier zurück.
  const openInWindow = useCallback(
    async (id: string) => {
      inWindow.current.add(id);
      try {
        await flushAll();
        await api.openDocWindow(id);
        await giveToWindow(id);
      } catch (e) {
        inWindow.current.delete(id);
        setError(t('Fenster konnte nicht geöffnet werden: {e}', { e: String(e) }));
      }
    },
    [api, giveToWindow],
  );
  // Aus einem Notizfenster: Link oder Person im Hauptfenster öffnen.
  const openInMain = useCallback(
    (r: MainRoute) => {
      // Aus dem eigenen Fenster zurück: direkt hier zeigen (das Fenster schließt gerade).
      if (r.view === 'doc' && r.moved) go({ view: 'doc', id: r.id });
      else if (r.view === 'doc') openDoc(r.id);
      else go({ view: 'person', id: r.id });
    },
    [openDoc, go],
  );
  // Was währenddessen kommt, wartet, bis die App wieder frei ist. Ist die Bibliothek dann eine andere,
  // gibt es die Notiz womöglich nicht mehr.
  const waiting = useRef<{ run: () => void; library: number | null }[]>([]);
  const library = useRef<number | null>(null);
  library.current = sync?.generation ?? library.current;
  useEffect(() => {
    const soon = (run: () => void) => void (coveredRef.current ? waiting.current.push({ run, library: library.current }) : run());
    const offs = [
      api.onOpenInMain((to) => soon(() => openInMain(to))),
      // Ein Notizfenster hat eine Notiz in einem eigenen Fenster geöffnet. Bis das hier an der Reihe ist, kann es wieder zu sein.
      api.onDocWindowOpened((id) =>
        soon(async () => {
          await flushAll();
          if (await api.docWindowOpen(id).catch(() => true)) await giveToWindow(id);
        }),
      ),
    ];
    return () => offs.forEach((off) => off());
  }, [api, coveredRef, openInMain, giveToWindow]);
  useEffect(() => {
    if (coveredRef.current || !waiting.current.length) return;
    // Gerade gesperrt: Welche Bibliothek offen ist, steht gleich fest.
    if (sync && sync.generation === null) {
      const again = setTimeout(() => void loadSync(), 1000);
      return () => clearTimeout(again);
    }
    const later = waiting.current.splice(0);
    if (!replaced) later.filter((w) => w.library === library.current).forEach((w) => w.run());
  }, [covered, coveredRef, quitCancelled, replaced, sync, loadSync]);
  // Zweites Dokument neben dem Hauptdokument öffnen (nie dasselbe zweimal: zwei Editoren würden sich überschreiben).
  const openSide = useCallback(
    (id: string) => {
      const r = routeRef.current;
      if (r.view !== 'doc' || r.id === id) return;
      const show = () => go({ view: 'doc', id: r.id, side: id });
      if (!api.windowsSupported) return show();
      api.focusDocWindow(id).then((inWindow) => inWindow || show(), show);
    },
    [go, api],
  );
  // Leere Notizen verwerfen (nach „+ Neu“ ohne Eingabe): Wird ein Dokument verlassen, das nie
  // Inhalt hatte, wird es gelöscht und aus dem Verlauf genommen.
  const openDocs = useRef<string[]>([]);
  useEffect(() => {
    const open = route.view === 'doc' ? [route.id, ...(route.side ? [route.side] : [])] : [];
    const gone = openDocs.current.filter((id) => !open.includes(id));
    // Was ins eigene Fenster gewandert ist, wird nicht verworfen (gilt nur für dieses Verlassen).
    const left = gone.filter((id) => !inWindow.current.delete(id));
    openDocs.current = open;
    if (!left.length) return;
    void (async () => {
      await flushAll(); // Editor und Titel speichern beim Verlassen noch
      for (const id of left) {
        let gone = false;
        try {
          gone = await api.discardIfEmpty(id);
        } catch {
          // nicht verworfen ist kein Fehler für den Nutzer
        }
        if (!gone) continue;
        setHistory(({ stack: s, pos: p }) => {
          const current = s[p];
          const next = s
            .map((r) => (r.view === 'doc' && r.side === id ? { ...r, side: undefined } : r))
            .filter((r) => !(r.view === 'doc' && r.id === id));
          const at = next.findIndex((r) => r === current || (r.view === current.view && JSON.stringify(r) === JSON.stringify(current)));
          return next.length ? { stack: next, pos: Math.max(0, at) } : { stack: [{ view: 'timeline' }], pos: 0 };
        });
        setReload((n) => n + 1);
      }
    })();
  }, [route, api]);

  const back = useCallback(() => step(-1), [step]);
  const forward = useCallback(() => step(1), [step]);
  // Was nur die offene Notiz oder Person betrifft („schon entschieden“), steht nicht über der nächsten.
  const errorHere = useRef<string | null>(null);
  const onError = useCallback((m: string, here = false) => {
    errorHere.current = here ? m : null;
    setError(m);
  }, []);
  useEffect(() => {
    const m = errorHere.current;
    errorHere.current = null;
    if (m !== null) setError((e) => (e === m ? null : e));
  }, [route]);

  const openNew = useCallback(
    async (made: Promise<{ id: string }>) => {
      try {
        go({ view: 'doc', id: (await made).id, fresh: true });
      } catch (e) {
        setError(t('Dokument konnte nicht angelegt werden: {e}', { e: String(e) }));
      }
    },
    [go],
  );
  const create = useCallback((anchorAt?: number) => openNew(api.createDocument(localTimeZone(), anchorAt)), [api, openNew]);
  const createCanvas = useCallback(() => openNew(api.createCanvas(localTimeZone())), [api, openNew]);

  // Dateien außerhalb einer Notiz losgelassen: neue Notiz mit allen Dateien, Ankerzeit = Datum der
  // Dateien (EXIF, sonst Änderungsdatum; das früheste).
  const createFromFiles = useCallback(
    async (files: File[]) => {
      const added = [];
      const failed: string[] = [];
      for (const file of files) {
        try {
          added.push({ file, ...(await api.addAttachment(file)) });
        } catch (e) {
          failed.push(t('„{name}“: {e}', { name: file.name, e: String(e) }));
        }
      }
      if (failed.length) setError(t('Nicht gespeichert: {list}', { list: failed.join('; ') }));
      if (!added.length) return;
      try {
        const m = await api.createDocument(localTimeZone(), anchorFromFiles(added, now()));
        const blocks = [
          ...added.map((a) => attachmentBlock(a, a.file.name)),
          { id: globalThis.crypto?.randomUUID?.() ?? `p-${Date.now()}`, type: 'paragraph', props: {}, content: [], children: [] },
        ];
        await api.saveDocument(m.id, blocks);
        go({ view: 'doc', id: m.id });
      } catch (e) {
        setError(t('Notiz konnte nicht angelegt werden: {e}', { e: String(e) }));
      }
    },
    [api, go, now],
  );
  const [dropping, setDropping] = useState(false);
  const routeView = route.view;
  useEffect(() => {
    // In einer Notiz kümmern sich Editor und Dokumentansicht um Dateien.
    const outside = routeView !== 'doc';
    // dragover kommt laufend, solange gezogen wird; bleibt es aus, ist die Maus weg (WebKit
    // liefert bei dragleave kein verlässliches relatedTarget).
    let off: ReturnType<typeof setTimeout> | undefined;
    const over = (e: DragEvent) => {
      if (!hasFiles(e)) return;
      e.preventDefault(); // sonst öffnet das Fenster die Datei
      if (!outside || coveredRef.current) return;
      setDropping(true);
      clearTimeout(off);
      off = setTimeout(() => setDropping(false), 250);
    };
    const drop = (e: DragEvent) => {
      clearTimeout(off);
      setDropping(false);
      if (!hasFiles(e) || e.defaultPrevented) return;
      e.preventDefault();
      if (outside && !coveredRef.current && e.dataTransfer?.files.length) void trackSave(createFromFiles(Array.from(e.dataTransfer.files)));
    };
    window.addEventListener('dragover', over);
    window.addEventListener('drop', drop);
    return () => {
      clearTimeout(off);
      window.removeEventListener('dragover', over);
      window.removeEventListener('drop', drop);
    };
  }, [routeView, createFromFiles]);

  const runExport = useCallback(async () => {
    try {
      // Erst den Ordner wählen: Die Markdown-Erzeugung danach kann bei vielen Dokumenten dauern.
      setNotice({ text: t('Zielordner wählen …') });
      const dir = await api.chooseExportDir();
      if (dir === null) {
        setNotice({ text: t('Export abgebrochen.') });
        return;
      }
      setNotice({ text: t('Exportiere …') });
      const { exportAll } = await import('./editor/exportAll');
      const path = await exportAll(api, now());
      setNotice({ text: t('Exportiert (JSON mit Historie + Markdown) nach {path}', { path }) });
    } catch (e) {
      setNotice(null);
      setError(t('Export fehlgeschlagen: {e}', { e: String(e) }));
    }
  }, [api, now]);

  const onTrashed = useCallback(
    (m: DocumentMeta) => {
      dropRestored({ kind: 'document', id: m.id });
      toTimeline();
      setNotice({
        trashed: { kind: 'document', id: m.id },
        text: t('„{name}“ liegt jetzt im Papierkorb.', { name: documentLabel(m) }),
        action: {
          label: t('Rückgängig'),
          run: () =>
            api.restore(m.id).then(
              () => {
                setNotice(null);
                setReload((r) => r + 1);
              },
              (e) => setError(t('Wiederherstellen fehlgeschlagen: {e}', { e: String(e) })),
            ),
        },
      });
    },
    [api, toTimeline, dropRestored],
  );

  const goRef = useRef(go);
  useEffect(() => {
    goRef.current = go;
  }, [go]);
  const runVcardExport = useCallback(async () => {
    try {
      const { path, count } = await exportVcards(api, now());
      setNotice({
        text: count
          ? tn(count, '1 Person als vCard exportiert nach {path}', '{n} Personen als vCard exportiert nach {path}', { path })
          : t('Keine Personen zum Exportieren.'),
      });
    } catch (e) {
      setError(t('vCard-Export fehlgeschlagen: {e}', { e: String(e) }));
    }
  }, [api, now]);

  const onPersonTrashed = useCallback(
    (p: Person) => {
      dropRestored({ kind: 'person', id: p.id });
      go({ view: 'people' });
      setNotice({
        trashed: { kind: 'person', id: p.id },
        text: t('„{name}“ liegt jetzt im Papierkorb.', { name: p.displayName }),
        action: {
          label: t('Rückgängig'),
          run: () =>
            api.restorePerson(p.id).then(
              (r) => {
                personStore.remember([r]);
                setNotice(null);
                setReload((n) => n + 1);
              },
              (e) => setError(t('Wiederherstellen fehlgeschlagen: {e}', { e: String(e) })),
            ),
        },
      });
    },
    [api, go, dropRestored],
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
      answerQuit(api),
      api.onOpenTasks(() => {
        if (coveredRef.current) return;
        toggleOverlay(null);
        goRef.current({ view: 'tasks' });
      }),
    ];
    return () => offs.forEach((off) => off());
  }, [api, toggleOverlay]);
  const quit = useCallback(() => {
    api.requestQuit().catch((e) => setError(t('Beenden fehlgeschlagen: {e}', { e: String(e) })));
  }, [api]);
  const answerClose = useCallback(
    (choice: CloseAnswer) => {
      setAsking(false);
      api.answerClose(choice).catch((e) => setError(t('Einstellung nicht gespeichert: {e}', { e: String(e) })));
    },
    [api],
  );

  const commands: Command[] = [
    { id: 'new', label: t('Neues Dokument'), hint: keyLabel('Mod+N'), run: () => void create() },
    { id: 'new-canvas', label: t('Neues Canvas'), run: () => void createCanvas() },
    { id: 'new-task', label: t('Neue Aufgabe'), hint: keyLabel('Mod+Shift+N'), run: () => openTaskDialog(now()) },
    ...(api.windowsSupported && route.view === 'doc'
      ? [{ id: 'window', label: t('Notiz in neuem Fenster öffnen'), run: () => void openInWindow(route.id) }]
      : []),
    { id: 'timeline', label: t('Zur Timeline'), hint: 'Esc', run: () => go({ view: 'timeline' }) },
    { id: 'goto-yesterday', label: t('Gehe zu gestern'), run: () => go({ view: 'timeline', at: parseDay('gestern', now())! }) },
    { id: 'goto-date', label: t('Gehe zu Datum …'), hint: t('z. B. 3.11.'), fill: t('gehe zu ') },
    { id: 'tasks', label: t('Aufgaben anzeigen'), run: () => go({ view: 'tasks' }) },
    { id: 'topics', label: t('Themen öffnen'), run: () => go({ view: 'topics' }) },
    { id: 'new-topic', label: t('Neues Thema'), run: () => go({ view: 'topics', focusNew: true }) },
    { id: 'links', label: t('Links öffnen'), run: () => go({ view: 'links' }) },
    { id: 'new-link', label: t('Neuer Link'), run: () => go({ view: 'links', focusNew: true }) },
    { id: 'people', label: t('Personen öffnen'), run: () => go({ view: 'people' }) },
    { id: 'new-person', label: t('Neue Person'), run: () => go({ view: 'people', focusNew: true }) },
    { id: 'graph', label: t('Graph öffnen'), run: () => go({ view: 'graph' }) },
    { id: 'trash', label: t('Papierkorb öffnen'), run: () => go({ view: 'trash' }) },
    { id: 'backups', label: t('Backups öffnen'), run: () => go({ view: 'backups' }) },
    { id: 'library', label: t('Speicherort der Bibliothek'), run: () => go({ view: 'library' }) },
    ...(sync?.available && sync.openConflicts > 0 ? [{ id: 'conflicts', label: t('Auf zwei Geräten Geändertes ansehen'), run: () => go({ view: 'sync' }) }] : []),
    ...(sync?.available && sync.openQuestions > 0 ? [{ id: 'questions', label: t('Gelöscht oder behalten: ansehen'), run: () => go({ view: 'sync' }) }] : []),
    ...(syncAvailable ? [{ id: 'sync', label: t('Sync öffnen'), run: () => go({ view: 'sync' }) }] : []),
    { id: 'export', label: t('Alles exportieren (JSON + Markdown + vCard) …'), run: () => void runExport() },
    { id: 'export-vcard', label: t('Personen als vCard exportieren'), run: () => void runVcardExport() },
    { id: 'settings', label: t('Einstellungen'), hint: keyLabel('Mod+,'), run: () => go({ view: 'settings' }) },
    { id: 'help', label: t('Tastenkürzel anzeigen'), hint: keyLabel('Mod+/'), run: () => toggleOverlay('help') },
    { id: 'about', label: t('Über Weile (Version, Lizenz)'), run: () => go({ view: 'about' }) },
    ...(desktop ? [{ id: 'quit', label: t('Weile beenden'), hint: keyLabel('Mod+Q'), run: quit }] : []),
  ];

  // Strg/⌘ + K, Strg/⌘ + /, Strg/⌘ + , und Strg/⌘ + Q in der Capture-Phase, damit der Editor sie nicht
  // vorher abfängt. (Unter macOS kommt ⌘Q über das App-Menü, siehe background.rs.)
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!(e.metaKey || e.ctrlKey) || e.altKey || e.shiftKey) return;
      // Beim Aufnehmen eines neuen Schnellnotiz-Kürzels gehört der Tastendruck dem Aufnahmefeld.
      if (e.target instanceof Element && e.target.closest('.wl-help__recorder')) return;
      if (desktop && isQuitKey(e)) {
        e.preventDefault();
        e.stopPropagation();
        quit();
        return;
      }
      if (coveredRef.current) return;
      if (e.key === ',') {
        e.preventDefault();
        e.stopPropagation();
        toggleOverlay(null);
        goRef.current({ view: 'settings' });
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
        if (coveredRef.current) return;
        toggleOverlay(null);
        void createRef.current(at);
      }),
    [api, toggleOverlay],
  );
  // Systemweites Kürzel bzw. Tray-Eintrag „Neue Aufgabe“.
  useEffect(() => api.onQuickTask((at) => coveredRef.current || openTaskDialog(at)), [api, openTaskDialog]);
  const taskCreated = useCallback(
    ({ documentId, blockId, target }: QuickTaskCreated) => {
      toggleOverlay(null);
      setReload((r) => r + 1);
      setNotice({
        text: target ? t('Aufgabe an „{title}“ angehängt.', { title: target }) : t('Aufgabe angelegt.'),
        action: { label: t('Öffnen'), run: () => openDoc(documentId, blockId) },
      });
    },
    [toggleOverlay, openDoc],
  );

  // Fehlgeschlagene Backups melden (beim Start und wenn die stündliche Prüfung scheitert).
  useEffect(() => {
    const check = () =>
      api.backupStatus().then(
        (s) => {
          if (s?.warnings.length)
            setNotice({ text: s.warnings.join(' '), action: { label: t('Backups öffnen'), run: () => goRef.current({ view: 'backups' }) } });
        },
        () => {},
      );
    void check();
    return api.onBackupWarning(() => void check());
  }, [api]);

  useEffect(() => watchLabels(api), [api]);
  useEffect(() => {
    docLinkStore.setOpenHandler(openDoc);
    docLinkStore.setLoader((id) => api.documentMeta(id));
    personStore.setOpenHandler((id) => go({ view: 'person', id }));
    personStore.setLoader((id) => api.getPerson(id));
  }, [api, go, openDoc]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (coveredRef.current) return;
      const mod = e.metaKey || e.ctrlKey;
      if (mod && e.shiftKey && !e.altKey && e.key.toLowerCase() === 'n') {
        e.preventDefault();
        openTaskDialog(now());
      } else if (mod && e.key.toLowerCase() === 'n') {
        e.preventDefault();
        void create();
      } else if (mod && e.key === '[') {
        e.preventDefault();
        back();
      } else if (mod && e.key === ']') {
        e.preventDefault();
        forward();
      } else if (e.key === 'Escape' && route.view !== 'timeline' && !overlay && !isTyping(e.target)) {
        // Aus einem Thema zurück zur Themenliste, sonst zur Timeline.
        if (route.view === 'doc' && openIsTopic) toTopics();
        else toTimeline();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [create, back, forward, toTopics, toTimeline, route.view, overlay, openIsTopic, openTaskDialog, now]);

  const app = (
    <AppFrame className={`wl-app wl-app--${theme}`} inert={covered}>
      <header className="wl-topbar">
        <span className="wl-brand">
          <Logo size={26} title="Weile" />
        </span>
        <nav className="wl-nav" aria-label={t('Bereiche')}>
          <button
            type="button"
            className="wl-nav__item"
            aria-current={route.view === 'timeline' || (route.view === 'doc' && !openIsTopic) ? 'page' : undefined}
            title={t('Timeline (Esc)')}
            onClick={() => go({ view: 'timeline' })}
          >
            {t('Timeline')}
          </button>
          <button
            type="button"
            className="wl-nav__item"
            aria-current={route.view === 'topics' || (route.view === 'doc' && openIsTopic) ? 'page' : undefined}
            onClick={() => go({ view: 'topics' })}
          >
            {t('Themen')}
          </button>
          <button
            type="button"
            className="wl-nav__item"
            aria-current={route.view === 'links' ? 'page' : undefined}
            onClick={() => go({ view: 'links' })}
          >
            {t('Links')}
          </button>
          <button
            type="button"
            className="wl-nav__item"
            aria-current={route.view === 'tasks' ? 'page' : undefined}
            onClick={() => go({ view: 'tasks' })}
          >
            {t('Aufgaben')}
          </button>
          <button
            type="button"
            className="wl-nav__item"
            aria-current={route.view === 'people' || route.view === 'person' ? 'page' : undefined}
            onClick={() => go({ view: 'people' })}
          >
            {t('Personen')}
          </button>
          <button
            type="button"
            className="wl-nav__item"
            aria-current={route.view === 'graph' ? 'page' : undefined}
            onClick={() => go({ view: 'graph' })}
          >
            {t('Graph')}
          </button>
          {(route.view === 'trash' ||
            route.view === 'backups' ||
            route.view === 'library' ||
            route.view === 'sync' ||
            route.view === 'settings' ||
            route.view === 'about') && (
            <span className="wl-nav__item" aria-current="page">
              {t({ trash: 'Papierkorb', backups: 'Backups', library: 'Speicherort', sync: 'Sync', settings: 'Einstellungen', about: 'Über Weile' }[route.view])}
            </span>
          )}
        </nav>
        <span className="wl-spacer" />
        {/* Auf der Timeline gibt es ein eigenes Suchfeld; die Palette bleibt dort über Strg/⌘ + K erreichbar. */}
        {route.view !== 'timeline' && (
          <button type="button" className="wl-btn wl-btn--quiet" onClick={() => toggleOverlay('palette')} title={t('Suchen und Befehle ({key})', { key: keyLabel('Mod+K') })}>
            {t('Suchen …')} <kbd>{keyLabel('Mod+K')}</kbd>
          </button>
        )}
        <SyncBadge status={sync} now={now} onOpen={() => go({ view: 'sync' })} />
        <Menu
          label={t('Weitere Aktionen')}
          items={[
            { label: t('Papierkorb'), run: () => go({ view: 'trash' }) },
            { label: t('Backups'), run: () => go({ view: 'backups' }) },
            { label: t('Speicherort'), run: () => go({ view: 'library' }) },
            ...(syncAvailable ? [{ label: t('Sync'), run: () => go({ view: 'sync' }) }] : []),
            { label: t('Alles exportieren …'), run: () => void runExport() },
            { label: t('Einstellungen'), hint: keyLabel('Mod+,'), run: () => go({ view: 'settings' }) },
            { label: t('Tastenkürzel'), hint: keyLabel('Mod+/'), run: () => toggleOverlay('help') },
            { label: t('Über Weile'), run: () => go({ view: 'about' }) },
          ]}
        />
        <span className="wl-new">
          <button type="button" className="wl-btn wl-btn--primary" onClick={() => void create()} title={t('Neues Dokument ({key})', { key: keyLabel('Mod+N') })}>
            {t('+ Neu')}
          </button>
          <Menu
            label={t('Was neu angelegt wird')}
            className="wl-btn wl-btn--primary wl-new__more"
            items={[
              { label: t('Notiz'), hint: keyLabel('Mod+N'), run: () => void create() },
              { label: t('Canvas (Karten und Pfeile)'), run: () => void createCanvas() },
            ]}
          >
            ▾
          </Menu>
        </span>
      </header>
      {dropping && (
        <div className="wl-dropzone" aria-hidden="true">
          <p>{t('Loslassen: neue Notiz mit diesen Dateien')}</p>
          <p className="wl-hint">{t('Zeitpunkt der Notiz ist das Datum der Datei (bei Fotos die Aufnahme).')}</p>
        </div>
      )}
      {error && (
        <div className="wl-error" role="alert">
          <span>{error}</span>
          <button type="button" className="wl-btn" onClick={() => setError(null)}>
            {t('Schließen')}
          </button>
        </div>
      )}
      {joined && <JoinedNotice joined={joined} onBackups={() => go({ view: 'backups' })} onClose={forgetJoined} />}
      {restored && (
        <div className="wl-notice wl-notice--app" role="status">
          <span>{t('Die Sicherung ist wiederhergestellt. Sync ist auf diesem Gerät jetzt aus.')}</span>
          <button
            type="button"
            className="wl-btn"
            onClick={() => {
              forgetRestored();
              go({ view: 'sync' });
            }}
          >
            {t('Sync öffnen …')}
          </button>
          <button type="button" className="wl-btn wl-btn--quiet" aria-label={t('Hinweis schließen')} onClick={forgetRestored}>
            ×
          </button>
        </div>
      )}
      {notice && (
        <div className="wl-notice wl-notice--app" role="status">
          <span>{notice.text}</span>
          {notice.action && (
            <button type="button" className="wl-btn" onClick={notice.action.run}>
              {notice.action.label}
            </button>
          )}
          <button type="button" className="wl-btn wl-btn--quiet" aria-label={t('Hinweis schließen')} onClick={() => setNotice(null)}>
            ×
          </button>
        </div>
      )}
      {route.view === 'timeline' ? (
        <TimelineView
          key={`tl-${pos}-${reload}`}
          api={api}
          now={now}
          goTo={route.at}
          place={places.current.get(route)}
          onPlace={(p) => places.current.set(route, p)}
          onOpen={(id) => openDoc(id)}
          onOpenWindow={api.windowsSupported ? (id) => void openInWindow(id) : undefined}
          onCreate={(at) => void create(at)}
          onError={onError}
        />
      ) : route.view === 'topics' ? (
        <TopicsView
          key={`topics-${pos}-${reload}`}
          {...listPlace(route)}
          api={api}
          focusNew={route.focusNew}
          onOpen={(id, fresh) => (fresh ? go({ view: 'doc', id, fresh }) : openDoc(id))}
          onError={onError}
        />
      ) : route.view === 'links' ? (
        <LinksView key={`links-${pos}-${reload}`} {...listPlace(route)} api={api} focusNew={route.focusNew} onOpen={openDoc} onError={onError} />
      ) : route.view === 'graph' ? (
        <GraphView
          key={`graph-${pos}-${reload}`}
          api={api}
          focus={route.focus}
          onOpenDocument={(id) => openDoc(id)}
          onOpenPerson={(id) => go({ view: 'person', id })}
          onError={onError}
        />
      ) : route.view === 'tasks' ? (
        <TasksView
          key={`tasks-${pos}-${reload}`}
          api={api}
          now={now}
          onOpen={(id, block) => openDoc(id, block)}
          onNewTask={() => openTaskDialog(now())}
          onError={onError}
        />
      ) : route.view === 'trash' ? (
        <TrashView key={`trash-${pos}`} api={api} onError={onError} onChanged={checkTrashed} />
      ) : route.view === 'library' ? (
        <LibraryView key={`library-${pos}`} api={api} />
      ) : route.view === 'sync' ? (
        <SyncView
          key={`sync-${pos}`}
          api={api}
          now={now}
          onConnect={(peer) => setConnect({ peer })}
          onOpenConflict={(c) => (c.objectKind === 'person' ? go({ view: 'person', id: c.objectId, field: c.target }) : openDoc(c.objectId, c.objectKind === 'block' ? c.target : undefined))}
          onOpenObject={({ kind, id }) => (kind === 'person' ? go({ view: 'person', id }) : openDoc(id))}
        />
      ) : route.view === 'settings' ? (
        <SettingsView
          key={`settings-${pos}`}
          api={api}
          now={now}
          onOpen={(view) => go({ view })}
          onOpenRef={(ref) => (ref.kind === 'person' ? go({ view: 'person', id: ref.id }) : openDoc(ref.id))}
          jump={route.jump}
          onCover={setDeciding}
          onError={onError}
        />
      ) : route.view === 'about' ? (
        <AboutView key={`about-${pos}`} api={api} onError={onError} />
      ) : route.view === 'backups' ? (
        <BackupSettings key={`backups-${pos}`} api={api} page />
      ) : route.view === 'people' ? (
        <PeopleView
          key={`people-${pos}-${reload}`}
          {...listPlace(route)}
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
          focusField={route.field}
          onOpenDocument={(docId) => openDoc(docId)}
          onTrashed={onPersonTrashed}
          onRestored={checkTrashed}
          onError={onError}
          onCover={setDeciding}
        />
      ) : (
        <div className={route.side ? 'wl-split wl-split--two' : 'wl-split'}>
          <NoteBoundary key={route.id} onClose={() => (openIsTopic ? toTopics() : toTimeline())}>
            <DocumentView
              api={api}
              id={route.id}
              now={now}
              theme={theme}
              autoFocus={route.fresh}
              focusBlock={route.block}
              onOpen={openDoc}
              onOpenPerson={(personId) => go({ view: 'person', id: personId })}
              onOpenSide={openSide}
              onOpenWindow={api.windowsSupported ? (docId) => void openInWindow(docId) : undefined}
              onBack={() => (pos > 0 ? back() : go({ view: openIsTopic ? 'topics' : 'timeline' }))}
              onClose={() => (openIsTopic ? toTopics() : toTimeline())}
              onKind={(kind) => setOpenKind((p) => (p?.id === route.id && p.kind === kind ? p : { id: route.id, kind }))}
              hideSidebar={route.side !== undefined}
              onOpenGraph={(focus) => go({ view: 'graph', focus })}
              onTrashed={onTrashed}
              onRestored={checkTrashed}
              onError={onError}
              onCover={setDeciding}
            />
          </NoteBoundary>
          {route.side && (
            <NoteBoundary key={`side-${route.side}`} side onClose={() => go({ view: 'doc', id: route.id })}>
              <DocumentView
                api={api}
                id={route.side}
                now={now}
                theme={theme}
                onOpen={openDoc}
                onOpenPerson={(personId) => go({ view: 'person', id: personId })}
                onTrashed={onTrashed}
                onRestored={checkTrashed}
                onError={onError}
                onCover={setDeciding}
                side={{
                  onClose: () => go({ view: 'doc', id: route.id }),
                  onSwap: () => go({ view: 'doc', id: route.side!, side: route.id }),
                  onPromote: () => go({ view: 'doc', id: route.side! }),
                }}
              />
            </NoteBoundary>
          )}
        </div>
      )}
      {palette && (
        <CommandPalette
          api={api}
          commands={commands}
          onOpenDocument={openDoc}
          onOpenPerson={(id) => go({ view: 'person', id })}
          onOpenDocumentSide={route.view === 'doc' ? openSide : undefined}
          onGoTo={(at) => go({ view: 'timeline', at })}
          onNewTask={(text) => openTaskDialog(now(), text)}
          now={now}
          onClose={() => toggleOverlay(null)}
          onError={onError}
        />
      )}
      {overlay === 'help' && <ShortcutHelp onClose={() => toggleOverlay(null)} />}
      {overlay === 'task' && (
        <QuickTaskDialog api={api} at={taskDialog.at} initialText={taskDialog.text} now={now} onCreated={taskCreated} onClose={() => toggleOverlay(null)} />
      )}
      {/* In einer anderen Bibliothek ist, was verschwindet, nicht beantwortet. */}
      {question && !replaced && (
        <FloatingNotice text={question.text}>
          {question.ask && (
            <button
              type="button"
              className="wl-btn"
              onClick={() => {
                setQuestion(null);
                go({ view: 'sync' });
              }}
            >
              {t('Ansehen')}
            </button>
          )}
          <button type="button" className="wl-btn wl-btn--quiet" aria-label={t('Hinweis schließen')} onClick={() => setQuestion(null)}>
            ×
          </button>
        </FloatingNotice>
      )}
      {/* Erst danach: Es steht immer nur eine Meldung da, und keine ersetzt die andere. */}
      {!question && restoredThere.text !== null && !replaced && (
        <FloatingNotice text={restoredThere.text}>
          {restoredThere.open && (
            <button type="button" className="wl-btn" onClick={restoredThere.open}>
              {t('Öffnen')}
            </button>
          )}
          <button type="button" className="wl-btn wl-btn--quiet" aria-label={t('Hinweis schließen')} onClick={restoredThere.close}>
            ×
          </button>
        </FloatingNotice>
      )}
      {!question && restoredThere.text === null && mailOff && !replaced && (
        <FloatingNotice text={t('Der Mail-Eingang ist hier jetzt aus: Er läuft auf einem anderen Gerät.')}>
          <button type="button" className="wl-btn" onClick={openMailSettings}>
            {t('Einstellungen')}
          </button>
          <button type="button" className="wl-btn wl-btn--quiet" aria-label={t('Hinweis schließen')} onClick={() => setMailOff(false)}>
            ×
          </button>
        </FloatingNotice>
      )}
      {replaced && <LibraryReplaced reload={reloadApp} />}
    </AppFrame>
  );

  // Neben der App, nicht darin: `inert` gilt für alles darunter.
  return (
    <>
      {app}
      {covered && <ReturnFocus />}
      {connect && sync && (
        <SyncConnect
          api={api}
          status={sync}
          peer={connect.peer}
          onStart={newAttempt}
          onClose={(text, connected) => {
            setConnect(null);
            if (text) setNotice({ text, sync: true, connected });
          }}
          onBackups={() => {
            setConnect(null);
            go({ view: 'backups' });
          }}
          reload={reloadApp}
        />
      )}
      {joining && <SyncProgress name={null} joining={joining} cancelling={false} onCancel={() => void api.syncCancelConnect().catch(() => {})} />}
      {pairing && (
        <SyncPairing
          key={pairing.code}
          pairing={pairing}
          documents={sync!.documents}
          onAnswer={(ok) => api.syncAnswerPairing(ok)}
          onCancel={() => void api.syncCancelConnect().catch(() => {})}
          onHide={() => setHidden(pairing.code)}
        />
      )}
      {asking && <CloseQuestion onAnswer={answerClose} />}
      <Quitting api={api} />
    </>
  );
}
