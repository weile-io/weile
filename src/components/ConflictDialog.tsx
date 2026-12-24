import { useCallback, useEffect, useId, useRef, useState, useSyncExternalStore, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
import type { ConflictSide, ConflictView, WeileApi } from '../api/types';
import { docLinkStore, personStore } from '../editor/docLinkStore';
import { attachmentHost } from '../lib/attachments';
import { afterwards, emptyText, sideViews, targetLabel, type SideView } from '../lib/conflicts';
import { wordDiff } from '../lib/diff';
import { errorKind, errorText, reloadSync } from '../lib/sync';
import { formatLongDay, formatTime } from '../lib/time';
import { t, tj, tn } from '../i18n';
import { ReturnFocus } from './SyncPairing';

const NONE: ConflictView[] = [];

interface Options {
  api: WeileApi;
  /** Die offene Notiz oder Person. */
  id: string;
  /** Liegt im Papierkorb oder zeigt einen früheren Stand: Es gibt nichts zu wählen. */
  readOnly: boolean;
  /** Speichert Ungespeichertes; `false`: Es gelang nicht. */
  save: () => Promise<boolean>;
  /** Vor der Wahl, wenn sich dadurch ändert, was zu sehen ist; `null`: Sie gelang nicht. */
  onOwn: (view: ConflictView, side: ConflictSide | null) => void;
  /** Die Wahl gilt. */
  onChosen?: (view: ConflictView) => void;
  onError: (message: string) => void;
  /** Der Dialog liegt über der App: Darunter ist nichts zu bedienen. */
  onCover?: (covered: boolean) => void;
  /** Fokus, wenn es den Knopf nicht mehr gibt, der den Dialog bei `target` öffnete. */
  focusBack: (target: string | null) => void;
}

/**
 * Was an der offenen Notiz oder Person zu entscheiden ist, und der Dialog dazu. `load` liest neu; aufzurufen ist es nur,
 * wenn etwas von anderswo kam oder schon etwas offen ist, nie bei jeder Speicherung.
 */
export function useConflicts({ api, id, readOnly, save, onOwn, onChosen, onError, onCover, focusBack }: Options) {
  const [found, setFound] = useState(NONE);
  const [dialog, setDialog] = useState<'opening' | { views: ConflictView[]; target: string | null } | null>(null);
  const known = useRef(found);
  known.current = found;
  const asked = useRef(0);
  const put = useCallback(
    (views: ConflictView[]) => {
      asked.current++; // was noch unterwegs ist, ist älter
      const before = known.current;
      if (!views.length && !before.length) return;
      known.current = views.length ? views : NONE;
      setFound(known.current);
      // Wie viele es sind, steht auch in der Kopfzeile. Tippen und Löschen meldet dort niemand.
      if (views.length !== before.length) reloadSync(api);
    },
    [api],
  );
  const load = useCallback(() => {
    const mine = ++asked.current;
    // Scheitert es, bleibt der letzte Stand, bis zum nächsten Anlass.
    api.syncConflicts(id).then(
      (views) => mine === asked.current && put(views),
      () => {},
    );
  }, [api, id, put]);
  useEffect(
    () => () => {
      asked.current++;
      setFound(NONE);
    },
    [api, id],
  );

  const now = useRef({ save, onOwn, onChosen, onError, onCover, focusBack });
  now.current = { save, onOwn, onChosen, onError, onCover, focusBack };
  const isOpen = useRef(false);
  const from = useRef<string | null>(null);
  // Zählt Öffnen und Schließen: Was zu einem früheren Mal gehört, kommt zu spät.
  const turn = useRef(0);
  const close = useCallback((message?: string) => {
    turn.current++;
    isOpen.current = false;
    now.current.onCover?.(false);
    setDialog(null);
    if (message) now.current.onError(message);
  }, []);
  const open = useCallback(
    async (target: string | null = null) => {
      if (isOpen.current) return;
      isOpen.current = true;
      const mine = ++turn.current;
      from.current = target;
      // Ab hier ist nichts mehr zu tippen, was im Dialog fehlte.
      now.current.onCover?.(true);
      setDialog('opening');
      try {
        const saved = await now.current.save();
        if (mine !== turn.current) return;
        if (!saved) return close(t('Deine letzte Eingabe ließ sich nicht speichern. Damit sie nicht verloren geht, kannst du erst wählen, wenn das Speichern wieder gelingt.'));
        const views = await api.syncConflicts(id);
        if (mine !== turn.current) return;
        put(views);
        if (views.length) setDialog({ views, target });
        else close(t('Hier ist nichts mehr zu entscheiden.'));
      } catch (e) {
        if (mine === turn.current) close(t('Die Fassungen konnten nicht geladen werden: {e}', { e: errorText(e) }));
      }
    },
    [api, id, put, close],
  );
  useEffect(
    () => () => {
      turn.current++;
      if (isOpen.current) now.current.onCover?.(false);
      isOpen.current = false;
    },
    [],
  );

  const choose = async (view: ConflictView, side: ConflictSide) => {
    if (!side.current) now.current.onOwn(view, side);
    try {
      await api.syncResolveConflict(view, side.uid);
    } catch (e) {
      now.current.onOwn(view, null);
      throw e;
    }
    now.current.onChosen?.(view);
  };
  const reload = async () => {
    const views = await api.syncConflicts(id);
    put(views);
    return views;
  };

  // Nach `ReturnFocus`: Der Knopf von eben ist mit der letzten Wahl oft verschwunden.
  const was = useRef(false);
  useEffect(() => {
    if (was.current && !dialog && (document.activeElement === document.body || !document.activeElement)) now.current.focusBack(from.current);
    was.current = dialog !== null;
  }, [dialog]);

  return {
    views: readOnly ? NONE : found,
    load,
    /** Nach dem eigenen Speichern: Ist etwas offen, kann es erledigt sein. */
    any: useCallback(() => known.current.length > 0, []),
    open: useCallback((target?: string | null) => void open(target), [open]),
    dialog: dialog && (
      <>
        <ReturnFocus />
        {dialog === 'opening' ? (
          <Frame busy={false} onClose={close}>
            <p role="status">{t('Lädt …')}</p>
          </Frame>
        ) : (
          <ConflictDialog views={dialog.views} target={dialog.target} onChoose={choose} reload={reload} onClose={close} />
        )}
      </>
    ),
  };
}

/** In der Kopfzeile der Notiz oder Person, damit der Text nicht rückt. Ist dort wenig Platz, steht nur die Zahl auf dem Knopf. */
export function ConflictLine({ count, onOpen }: { count: number; onOpen: () => void }) {
  if (!count) return null;
  return (
    <span className="wl-conflicts" role="group" aria-label={t('Auf zwei Geräten geändert')}>
      <span className="wl-conflicts__long">{tn(count, '{n} Stelle auf zwei Geräten geändert', '{n} Stellen auf zwei Geräten geändert')}</span>
      <button type="button" className="wl-btn wl-btn--small" title={t('Auf zwei Geräten geändert')} onClick={onOpen}>
        <span className="wl-conflicts__long">{t('Ansehen')}</span>
        <span className="wl-conflicts__short" aria-hidden="true">
          {tn(count, '{n} Stelle', '{n} Stellen')}
        </span>
      </button>
    </span>
  );
}

/** Knopf an einem Feld (Titel, Angaben einer Person). */
export function ConflictButton({ field, onOpen }: { field: string; onOpen: () => void }) {
  return (
    <button type="button" className="wl-btn wl-btn--small wl-conflict-pick" title={t('Auf zwei Geräten geändert')} aria-label={t('{field}: Fassung wählen', { field })} onClick={onOpen}>
      {t('Fassung wählen')}
    </button>
  );
}

const when = (ms: number) => `${formatLongDay(ms)}, ${formatTime(ms)}`;
const keyOf = (v: ConflictView) => `${v.conflict.objectKind}:${v.conflict.target}`;

/** Das Fenster selbst: Titel, Schließen, Escape, und Tab bleibt darin. `busy`: gerade nicht zu schließen. */
function Frame({ busy, onClose, top, children }: { busy: boolean; onClose: () => void; /** Wechselt es, geht es oben weiter. */ top?: unknown; children: ReactNode }) {
  const box = useRef<HTMLDivElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const id = useId();
  useEffect(() => {
    heading.current?.focus();
    box.current?.scrollTo?.({ top: 0 });
  }, [top]);
  return createPortal(
    <div className="wl-palette__backdrop">
      <div
        ref={box}
        className="wl-palette wl-help wl-connect wl-conflict"
        role="dialog"
        aria-modal="true"
        aria-labelledby={id}
        onKeyDown={(e) => {
          if (e.key === 'Escape') {
            e.stopPropagation();
            if (!busy) onClose();
          }
          if (e.key !== 'Tab') return;
          const stops = [...box.current!.querySelectorAll<HTMLElement>('button:not(:disabled)')];
          const at = stops.indexOf(document.activeElement as HTMLElement);
          const to = e.shiftKey ? (at <= 0 ? stops.length - 1 : null) : at === stops.length - 1 ? 0 : null;
          if (to === null) return;
          e.preventDefault();
          stops[to]?.focus();
        }}
      >
        <div className="wl-help__head">
          <h2 ref={heading} id={id} tabIndex={-1} className="wl-help__title">
            {t('Auf zwei Geräten geändert')}
          </h2>
          <button type="button" className="wl-btn wl-btn--quiet" aria-disabled={busy || undefined} onClick={() => !busy && onClose()}>
            {t('Schließen')}
          </button>
        </div>
        {children}
      </div>
    </div>,
    document.body,
  );
}

interface Props {
  views: ConflictView[];
  /** Womit es beginnt: ein Block, `title` oder ein Feld; `null`: vorn. */
  target: string | null;
  onChoose: (view: ConflictView, side: ConflictSide) => Promise<void>;
  /** Was danach noch zu entscheiden ist. */
  reload: () => Promise<ConflictView[]>;
  onClose: (message?: string) => void;
}

/** „Auf zwei Geräten geändert“: Jede Fassung mit Gerät, Zeitpunkt und dem, was an ihr anders ist; eine davon ist zu wählen. */
function ConflictDialog({ views, target, onChoose, reload, onClose }: Props) {
  // Was hier steht, ändert sich nur durch die eigene Wahl: Sonst träfe ein Klick etwas anderes als eben noch zu lesen war.
  const [list, setList] = useState(views);
  const [index, setIndex] = useState(() => Math.max(0, views.findIndex((v) => v.conflict.target === target)));
  const [failure, setFailure] = useState<string | null>(null);
  const [said, setSaid] = useState('');
  const [busy, setBusy] = useState(false);
  const working = useRef(false);
  const labels = useId();
  // Namen erwähnter Personen und Notizen kommen nach.
  useSyncExternalStore(docLinkStore.subscribe, docLinkStore.snapshot);
  useSyncExternalStore(personStore.subscribe, personStore.snapshot);

  const view = list[index];

  const go = (to: number) => {
    if (working.current || to < 0 || to >= list.length) return;
    setFailure(null);
    setSaid('');
    setIndex(to);
  };

  /** Weiter mit dem, was übrig ist: an derselben Stelle, wenn dort noch etwas offen ist. */
  const next = async (message: string | null) => {
    let left: ConflictView[];
    try {
      left = await reload();
    } catch (e) {
      // Entschieden ist es; was hier noch steht, gilt nicht mehr.
      return onClose(message ?? t('Die Fassungen konnten nicht geladen werden: {e}', { e: errorText(e) }));
    }
    if (!left.length) return onClose(message ?? undefined);
    const same = left.findIndex((v) => keyOf(v) === keyOf(view));
    setList(left);
    setIndex(same >= 0 ? same : Math.min(index, left.length - 1));
    setFailure(message);
    setSaid(message === null ? tn(left.length, 'Übernommen. Noch eine Stelle ist zu entscheiden.', 'Übernommen. Noch {n} Stellen sind zu entscheiden.') : '');
  };

  const choose = async (side: ConflictSide) => {
    if (working.current) return;
    working.current = true;
    setBusy(true);
    setFailure(null);
    setSaid('');
    try {
      let settled: string | null = null;
      try {
        await onChoose(view, side);
      } catch (e) {
        if (errorKind(e) !== 'settled') throw e;
        settled = errorText(e);
      }
      await next(settled);
    } catch (e) {
      setFailure(t('Das hat nicht geklappt: {e}', { e: errorText(e) }));
    }
    working.current = false;
    setBusy(false);
  };

  const deleted = view.conflict.kind === 'deleted';
  const sides = sideViews(view);
  const shown = sides.find((s) => s.side.current) ?? sides[0];
  const differs = sides.some((s) => s !== shown && s.side.block !== null === (shown.side.block !== null) && s.text !== shown.text);

  return (
    <Frame busy={busy} onClose={onClose} top={view}>
      <div className="wl-conflict__where">
        <p role="status">
          {said && <span>{said} </span>}
          <strong>{(list.length > 1 ? `${t('{i} von {n}', { i: index + 1, n: list.length })} · ` : '') + targetLabel(view)}</strong>
        </p>
        {list.length > 1 && (
          <span className="wl-conflict__nav">
            <button type="button" className="wl-btn wl-btn--small" disabled={index === 0} onClick={() => go(index - 1)}>
              {t('Zurück')}
            </button>
            <button type="button" className="wl-btn wl-btn--small" disabled={index === list.length - 1} onClick={() => go(index + 1)}>
              {t('Weiter')}
            </button>
          </span>
        )}
      </div>
      {failure && (
        <p className="wl-hint wl-hint--error" role="alert">
          {failure}
        </p>
      )}
      <p>{deleted ? t('Dieser Block wurde gelöscht und unabhängig davon geändert. Soll er weg oder bleiben?') : t('Hier gibt es mehrere Fassungen. Welche soll gelten?')}</p>
      {differs && (
        <p className="wl-hint wl-conflict__legend">
          {tj('Verglichen mit der Fassung, die gerade gezeigt wird: {added} steht nur hier, {removed} fehlt hier.', {
            added: <ins>{t('Unterstrichenes')}</ins>,
            removed: <del>{t('Durchgestrichenes')}</del>,
          })}
        </p>
      )}
      <ol className="wl-conflict__sides">
        {sides.map((s, i) => (
          <Side key={`${keyOf(view)}-${s.side.uid}`} n={i + 1} view={s} shown={shown} deleted={deleted} busy={busy} id={`${labels}-${i}`} onChoose={() => void choose(s.side)} />
        ))}
      </ol>
      <p className="wl-hint">{afterwards(view)}</p>
    </Frame>
  );
}

interface SideProps {
  n: number;
  view: SideView;
  shown: SideView;
  deleted: boolean;
  busy: boolean;
  id: string;
  onChoose: () => void;
}

function Side({ n, view: { side, text, notes, image }, shown, deleted, busy, id, onChoose }: SideProps) {
  const gone = side.block === null && side.text === null;
  let content: ReactNode;
  if (gone) content = t('Hier ist der Block gelöscht.');
  else if (side === shown.side || text === shown.text || (shown.side.block === null && shown.side.text === null)) content = text || <span className="wl-hint">{emptyText(side)}</span>;
  else
    content = (
      <>
        {wordDiff(shown.text, text).map((part, k) =>
          part.kind === 'same' ? <span key={k}>{part.text}</span> : part.kind === 'added' ? <ins key={k}>{part.text}</ins> : <del key={k}>{part.text}</del>,
        )}
        {!text && <span className="wl-hint"> {emptyText(side)}</span>}
      </>
    );
  return (
    <li className={side.current ? 'wl-conflict__side wl-conflict__side--current' : 'wl-conflict__side'}>
      <p className="wl-conflict__meta" id={id}>
        <strong>{t('Fassung {n}', { n })}</strong>
        <span>{side.device ?? t('Dieses Gerät')}</span>
        <span>{when(side.at)}</span>
        {side.current && <span className="wl-blockhistory__state wl-blockhistory__state--current">{t('Wird gerade gezeigt')}</span>}
      </p>
      {image && <img className="wl-conflict__image" src={attachmentHost.url(image)} alt={text} />}
      <p className="wl-conflict__text">{content}</p>
      {notes.length > 0 && (
        <ul className="wl-conflict__notes">
          {notes.map((note) => (
            <li key={note}>{note}</li>
          ))}
        </ul>
      )}
      <button type="button" className={gone ? 'wl-btn wl-btn--danger' : 'wl-btn'} aria-describedby={id} aria-disabled={busy || undefined} onClick={onChoose}>
        {gone ? t('Block löschen') : deleted ? t('Block behalten') : t('Diese Fassung nehmen')}
      </button>
    </li>
  );
}
