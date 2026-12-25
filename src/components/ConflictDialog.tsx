import { useCallback, useEffect, useId, useRef, useState, useSyncExternalStore, type ReactNode } from 'react';
import type { ConflictSide, ConflictView, WeileApi } from '../api/types';
import { docLinkStore, personStore } from '../editor/docLinkStore';
import { missingText, useAttachment } from '../lib/attachmentState';
import { afterwards, emptyText, sideViews, targetLabel, type SideView } from '../lib/conflicts';
import { wordDiff } from '../lib/diff';
import { errorKind, errorText, reloadSync } from '../lib/sync';
import { formatLongDay, formatTime } from '../lib/time';
import { t, tj, tn } from '../i18n';
import { Frame, Opening, useOpening, type OpeningOptions } from './DecideDialog';

const NONE: ConflictView[] = [];

interface Options extends Omit<OpeningOptions<unknown>, 'load' | 'failed'> {
  api: WeileApi;
  /** Die offene Notiz oder Person. */
  id: string;
  /** Liegt im Papierkorb oder zeigt einen früheren Stand: Es gibt nichts zu wählen. */
  readOnly: boolean;
  /** Vor der Wahl, wenn sich dadurch ändert, was zu sehen ist; `null`: Sie gelang nicht. */
  onOwn: (view: ConflictView, side: ConflictSide | null) => void;
  /** Die Wahl gilt. */
  onChosen?: (view: ConflictView) => void;
}

/**
 * Was an der offenen Notiz oder Person zu entscheiden ist, und der Dialog dazu. `load` liest neu; aufzurufen ist es nur,
 * wenn etwas von anderswo kam oder schon etwas offen ist, nie bei jeder Speicherung.
 */
export function useConflicts({ api, id, readOnly, save, onOwn, onChosen, gone, onError, onCover, focusBack }: Options) {
  const [found, setFound] = useState(NONE);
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

  const now = useRef({ onOwn, onChosen });
  now.current = { onOwn, onChosen };
  const { shown, open, close } = useOpening({
    save,
    load: async () => {
      const views = await api.syncConflicts(id);
      return { found: views.length ? views : null, use: () => put(views) };
    },
    failed: (e) => t('Die Fassungen konnten nicht geladen werden: {e}', { e }),
    gone,
    onError,
    onCover,
    focusBack,
  });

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

  return {
    views: readOnly ? NONE : found,
    load,
    /** Nach dem eigenen Speichern: Ist etwas offen, kann es erledigt sein. */
    any: useCallback(() => known.current.length > 0, []),
    open,
    dialog: shown && (
      <Opening title={t('Auf zwei Geräten geändert')} shown={shown} onClose={close}>
        {(views, target) => <ConflictDialog views={views} target={target} onChoose={choose} reload={reload} onClose={close} />}
      </Opening>
    ),
  };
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
    <Frame title={t('Auf zwei Geräten geändert')} busy={busy} onClose={onClose} top={view}>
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
          <Side key={`${keyOf(view)}-${s.side.uid}`} n={i + 1} view={s} shown={shown} deleted={deleted} busy={busy} id={`${labels}-${i}`} onChoose={view.more.includes(s.side) ? null : () => void choose(s.side)} />
        ))}
      </ol>
      <p className="wl-hint">{afterwards(view)}</p>
    </Frame>
  );
}

function SideImage({ url, alt }: { url: string; alt: string }) {
  const { missing, src, failed, loaded } = useAttachment(url);
  return (
    <>
      {missing && <p className="wl-hint">{missingText(missing)}</p>}
      <img className="wl-conflict__image" hidden={missing !== null} src={src} alt={alt} onError={failed} onLoad={loaded} />
    </>
  );
}

interface SideProps {
  n: number;
  view: SideView;
  shown: SideView;
  deleted: boolean;
  busy: boolean;
  id: string;
  /** `null`: steht neben einer Löschung und erst danach zur Wahl. */
  onChoose: (() => void) | null;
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
      {image && <SideImage key={image} url={image} alt={text} />}
      <p className="wl-conflict__text">{content}</p>
      {notes.length > 0 && (
        <ul className="wl-conflict__notes">
          {notes.map((note) => (
            <li key={note}>{note}</li>
          ))}
        </ul>
      )}
      {onChoose ? (
        <button type="button" className={gone ? 'wl-btn wl-btn--danger' : 'wl-btn'} aria-describedby={id} aria-disabled={busy || undefined} onClick={onChoose}>
          {gone ? t('Block löschen') : deleted ? t('Block behalten') : t('Diese Fassung nehmen')}
        </button>
      ) : (
        <p className="wl-hint">{t('Behältst du den Block, kannst du danach auch diese Fassung wählen. „Block löschen“ löscht sie mit.')}</p>
      )}
    </li>
  );
}
