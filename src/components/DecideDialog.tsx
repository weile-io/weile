// Was Konflikte und Löschfragen an der offenen Notiz oder Person gemeinsam haben: die Zeile in ihrer Kopfzeile, wie der
// Dialog aufgeht, und sein Rahmen (`Frame`, auch für andere Fragen).
import { useCallback, useEffect, useId, useRef, useState, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
import type { DocumentMeta } from '../api/types';
import { documentWhen } from '../editor/docLinkStore';
import { unsavedText } from '../lib/questions';
import { errorText } from '../lib/sync';
import { t, tn } from '../i18n';
import { pressOnce } from './Confirm';
import { Menu } from './Menu';
import { ReturnFocus } from './SyncPairing';

export interface OpeningOptions<T> {
  /** Speichert Ungespeichertes; `false`: Es gelang nicht. */
  save: () => Promise<boolean>;
  /** Liest frisch; `found: null`: Es ist nichts mehr zu entscheiden. `use` erst, wenn der Dialog noch gewollt ist. */
  load: () => Promise<{ found: T | null; use: () => void }>;
  /** Satz, wenn `load` scheitert. */
  failed: (e: string) => string;
  /** Die Notiz oder Person ist endgültig gelöscht: Zu entscheiden ist nichts mehr. */
  gone: boolean;
  /** `here`: Gilt nur für die offene Notiz oder Person und geht mit ihr. */
  onError: (message: string, here?: boolean) => void;
  /** Der Dialog liegt über der App: Darunter ist nichts zu bedienen. */
  onCover?: (covered: boolean) => void;
  /** Fokus, wenn es den Knopf nicht mehr gibt, der den Dialog bei `target` öffnete. */
  focusBack: (target: string | null) => void;
}

type Shown<T> = 'opening' | { value: T; target: string | null };

/** Öffnen: erst sperren, dann speichern, dann frisch laden. Was dabei nach dem Schließen noch eintrifft, zählt nicht mehr. */
export function useOpening<T>(options: OpeningOptions<T>) {
  const [shown, setShown] = useState<Shown<T> | null>(null);
  const now = useRef(options);
  now.current = options;
  const isOpen = useRef(false);
  const from = useRef<string | null>(null);
  // Zählt Öffnen und Schließen: Was zu einem früheren Mal gehört, kommt zu spät.
  const turn = useRef(0);
  const close = useCallback((message?: string, here = true) => {
    turn.current++;
    isOpen.current = false;
    now.current.onCover?.(false);
    setShown(null);
    if (message) now.current.onError(message, here);
  }, []);
  const start = useCallback(
    async (target: string | null) => {
      if (isOpen.current) return;
      isOpen.current = true;
      const mine = ++turn.current;
      from.current = target;
      // Ab hier ist nichts mehr zu tippen, was im Dialog fehlte.
      now.current.onCover?.(true);
      setShown('opening');
      try {
        const saved = await now.current.save();
        if (mine !== turn.current) return;
        if (!saved) return close(unsavedText(), false);
        const { found, use } = await now.current.load();
        if (mine !== turn.current) return;
        use();
        if (found !== null) setShown({ value: found, target });
        else close(t('Hier ist nichts mehr zu entscheiden.'));
      } catch (e) {
        if (mine === turn.current) close(now.current.failed(errorText(e)));
      }
    },
    [close],
  );
  useEffect(
    () => () => {
      turn.current++;
      if (isOpen.current) now.current.onCover?.(false);
      isOpen.current = false;
    },
    [],
  );
  const { gone } = options;
  useEffect(() => {
    if (gone && isOpen.current) close();
  }, [gone, close]);

  // Nach `ReturnFocus`: Der Knopf von eben ist mit der letzten Wahl oft verschwunden.
  const was = useRef(false);
  useEffect(() => {
    if (was.current && !shown && (document.activeElement === document.body || !document.activeElement)) now.current.focusBack(from.current);
    was.current = shown !== null;
  }, [shown]);

  return { shown, close: useCallback((message?: string) => close(message), [close]), open: useCallback((target: string | null = null) => void start(target), [start]) };
}

/** Der offene Dialog, davor „Lädt …“. */
export function Opening<T>({ title, shown, onClose, children }: { title: string; shown: Shown<T>; onClose: () => void; children: (value: T, target: string | null) => ReactNode }) {
  return (
    <>
      <ReturnFocus />
      {shown === 'opening' ? (
        <Frame title={title} busy={false} onClose={onClose}>
          <p role="status">{t('Lädt …')}</p>
        </Frame>
      ) : (
        children(shown.value, shown.target)
      )}
    </>
  );
}

interface LineProps {
  conflicts: number;
  onConflicts: (target: null) => void;
  question: boolean;
  onQuestion: () => void;
  /** Die anderen Notizen zum selben Termin. */
  eventNotes?: DocumentMeta[];
  onOpen?: (id: string) => void;
}

/**
 * In der Kopfzeile der Notiz oder Person: was dort zu entscheiden ist, sonst die Notizen zum selben Termin. Der Platz ist
 * immer frei gehalten, damit nichts rückt, wenn etwas kommt oder geht. Ist wenig da, steht nur die kurze Form auf dem Knopf.
 */
export function DecideLine({ conflicts, onConflicts, question, onQuestion, eventNotes = [], onOpen }: LineProps) {
  if (!conflicts && !question && !eventNotes.length) return <span className="wl-decide" />;
  const total = eventNotes.length + 1;
  const changed = tn(conflicts, '{n} Stelle auf zwei Geräten geändert', '{n} Stellen auf zwei Geräten geändert');
  const ask = t('Behalten oder löschen?');
  const toDecide = conflicts > 0 || question;
  const [long, short] =
    conflicts > 0 && question
      ? [tn(conflicts, 'Behalten oder löschen? Dazu {n} Stelle', 'Behalten oder löschen? Dazu {n} Stellen'), t('{n} offen', { n: conflicts + 1 })]
      : question
        ? [ask, t('Löschfrage')]
        : conflicts
          ? [changed, tn(conflicts, '{n} Stelle', '{n} Stellen')]
          : [t('Zu diesem Termin gibt es {n} Notizen', { n: total }), t('Termin: {n}', { n: total })];
  const about = toDecide ? short : t('{n} Notizen zum Termin', { n: total });
  // Was zu entscheiden ist, geht vor; die Notizen zum Termin stehen dann mit im Menü.
  const items = [
    ...(question ? [{ label: ask, run: onQuestion }] : []),
    ...(conflicts ? [{ label: changed, run: () => onConflicts(null) }] : []),
    ...eventNotes.map((m) => {
      const [title, when] = [m.title.trim(), documentWhen(m)];
      return { label: toDecide ? t('Zum Termin: {title}', { title: title || when }) : title || when, note: title ? when : undefined, run: () => onOpen?.(m.id) };
    }),
  ];
  const label = (
    <>
      <span className="wl-conflicts__long">{t('Ansehen')}</span>
      <span className="wl-conflicts__short"> {short}</span>
    </>
  );
  return (
    <span className="wl-decide">
      <span className={toDecide ? 'wl-conflicts' : 'wl-conflicts wl-conflicts--calm'} role="group" aria-label={toDecide ? t('Zu entscheiden') : t('Notizen zum Termin')}>
        <span className="wl-conflicts__long">{long}</span>
        {items.length > 1 || !toDecide ? (
          <Menu className="wl-btn wl-btn--small" label={`${t('Ansehen')}: ${about}`} items={items}>
            {label}
          </Menu>
        ) : (
          <button type="button" className="wl-btn wl-btn--small" title={long} onClick={items[0].run}>
            {label}
          </button>
        )}
      </span>
    </span>
  );
}

/**
 * Das Fenster selbst: Titel, Schließen, Escape, und Tab bleibt darin. `busy`: gerade nicht zu schließen. Den Fokus bekommt
 * `data-first`, sonst die Überschrift.
 */
export function Frame({ title, describedBy, busy, onClose, top, children }: { title: string; /** ID des Texts, um den es geht. */ describedBy?: string; busy: boolean; onClose: () => void; /** Wechselt es, geht es oben weiter. */ top?: unknown; children: ReactNode }) {
  const box = useRef<HTMLDivElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const id = useId();
  useEffect(() => {
    (box.current?.querySelector<HTMLElement>('[data-first]') ?? heading.current)?.focus();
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
        aria-describedby={describedBy}
        onKeyDown={(e) => {
          pressOnce(e);
          if (e.key === 'Escape') {
            e.stopPropagation();
            if (!busy) onClose();
          }
          if (e.key !== 'Tab') return;
          const stops = [...box.current!.querySelectorAll<HTMLElement>('button:not(:disabled), textarea')];
          const at = stops.indexOf(document.activeElement as HTMLElement);
          const to = e.shiftKey ? (at <= 0 ? stops.length - 1 : null) : at === stops.length - 1 ? 0 : null;
          if (to === null) return;
          e.preventDefault();
          stops[to]?.focus();
        }}
      >
        <div className="wl-help__head">
          <h2 ref={heading} id={id} tabIndex={-1} className="wl-help__title">
            {title}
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
