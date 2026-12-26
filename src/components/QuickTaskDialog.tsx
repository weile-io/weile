import { useEffect, useId, useRef, useState } from 'react';
import type { DocumentMeta, WeileApi } from '../api/types';
import { t } from '../i18n';
import { registerDraft, trackSave } from '../lib/pendingSaves';
import { quickTaskBlocks, splitDue } from '../lib/quickTask';
import { formatDue, formatLong, formatTime, localTimeZone, type Due } from '../lib/time';
import { cardTitle } from './ContextSidebar';
import { DuePicker } from './DuePicker';

export interface QuickTaskCreated {
  documentId: string;
  blockId: string;
  /** Titel der Notiz, wenn die Aufgabe an eine vorhandene angehängt wurde. */
  target: string | null;
}

interface Props {
  api: WeileApi;
  /** Zeitpunkt des Öffnens (z. B. Druck des systemweiten Kürzels): Zeitpunkt einer neuen Notiz. */
  at: number;
  /** Vorbelegter Text, z. B. aus der Befehlspalette („Aufgabe: …“). */
  initialText?: string;
  now: () => number;
  onCreated: (created: QuickTaskCreated) => void;
  onClose: () => void;
}

const SUGGESTIONS = 6;
const SEARCH_DELAY_MS = 150;

/**
 * „Neue Aufgabe“: ein Satz, optional mit Fälligkeit am Ende („… bis Fr“) und `#tags`. Landet als
 * Checklisten-Block in einer neuen kleinen Notiz zum Zeitpunkt `at` oder am Ende einer vorhandenen
 * Notiz bzw. eines Themas – auch einer, die gerade offen ist (ARCHITECTURE.md 6.5c).
 */
export function QuickTaskDialog({ api, at, initialText = '', now, onCreated, onClose }: Props) {
  const titleId = useId();
  const textId = useId();
  const [text, setText] = useState(initialText);
  // Von Hand gesetzte Fälligkeit; hat Vorrang vor der erkannten.
  const [manual, setManual] = useState<Due | null>(null);
  const [picking, setPicking] = useState(false);
  // Erkannte Wörter, die der Nutzer verworfen hat („morgen“ war doch Text).
  const [ignored, setIgnored] = useState<string | null>(null);
  const [target, setTarget] = useState<DocumentMeta | null>(null);
  const [choosing, setChoosing] = useState(false);
  const [query, setQuery] = useState('');
  const [found, setFound] = useState<DocumentMeta[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const textRef = useRef<HTMLInputElement>(null);

  const split = manual ? null : splitDue(text, now());
  const detected = split && split.matched !== ignored ? split : null;
  const due = manual ?? detected?.due ?? null;
  const finalText = (detected ? detected.text : text).trim();

  useEffect(() => {
    if (!choosing) return;
    let alive = true;
    const timer = setTimeout(() => {
      api.suggestDocuments(query.trim(), at).then(
        (docs) => alive && setFound(docs.filter((d) => d.kind !== 'canvas').slice(0, SUGGESTIONS)),
        () => alive && setFound([]),
      );
    }, SEARCH_DELAY_MS);
    return () => {
      alive = false;
      clearTimeout(timer);
    };
  }, [api, at, choosing, query]);

  const describe = (d: Due) => formatDue(d, now());

  // Beim Beenden zählt auch, was hier steht und noch nicht angelegt ist.
  const draft = useRef('');
  draft.current = text;
  const created = useRef(false);
  useEffect(() => registerDraft(() => (draft.current.trim() && !created.current ? { title: t('Neue Aufgabe'), text: draft.current } : null)), []);

  const create = async () => {
    if (!finalText || busy) return;
    setBusy(true);
    setError(null);
    try {
      const blocks = quickTaskBlocks(finalText, due && { ...due, tz: localTimeZone() });
      let documentId: string;
      if (target) {
        await api.appendBlocks(target.id, blocks);
        documentId = target.id;
      } else {
        const doc = await api.createDocument(localTimeZone(), at);
        await api.saveDocument(doc.id, blocks);
        documentId = doc.id;
      }
      created.current = true;
      onCreated({ documentId, blockId: blocks[0].id, target: target ? cardTitle(target) : null });
    } catch (e) {
      setError(t('Aufgabe nicht angelegt: {e}', { e: e instanceof Error ? e.message : String(e) }));
      setBusy(false);
    }
  };

  const chooseTarget = (doc: DocumentMeta | null) => {
    setTarget(doc);
    setChoosing(false);
    setQuery('');
    textRef.current?.focus();
  };

  return (
    <div className="wl-palette__backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <form
        className="wl-palette wl-help wl-quick-task"
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        onSubmit={(e) => {
          e.preventDefault();
          void trackSave(create()); // auch das Beenden wartet darauf
        }}
        onKeyDown={(e) => {
          if (e.key === 'Escape') {
            e.stopPropagation();
            if (choosing) setChoosing(false);
            else onClose();
          }
        }}
      >
        <div className="wl-help__head">
          <h2 className="wl-help__title" id={titleId}>
            {t('Neue Aufgabe')}
          </h2>
        </div>
        <div className="wl-quick-task__body">
          <label htmlFor={textId} className="wl-visually-hidden">
            {t('Aufgabe')}
          </label>
          <input
            id={textId}
            ref={textRef}
            className="wl-input"
            autoFocus
            value={text}
            placeholder={t('z. B. Steuer abgeben bis Fr #privat')}
            onChange={(e) => setText(e.target.value)}
          />
          <div className="wl-quick-task__row">
            <span className="wl-quick-task__label">{t('Fällig')}</span>
            {due ? (
              <span className="wl-chip wl-quick-task__chip">
                <span title={due.allDay ? undefined : formatLong(due.at)}>
                  {describe(due)}
                  {detected && !manual && <span className="wl-quick-task__from"> {t('(aus „{words}“)', { words: detected.matched })}</span>}
                </span>
                <button
                  type="button"
                  className="wl-quick-task__x"
                  aria-label={manual || !detected ? t('Fälligkeit entfernen') : t('„{words}“ als Text behalten', { words: detected.matched })}
                  title={manual || !detected ? t('Fälligkeit entfernen') : t('„{words}“ als Text behalten', { words: detected.matched })}
                  onClick={() => {
                    if (manual) setManual(null);
                    else if (detected) setIgnored(detected.matched);
                  }}
                >
                  ×
                </button>
              </span>
            ) : (
              <span className="wl-hint">{t('keine – oder am Ende tippen: „morgen“, „bis Fr 14 Uhr“')}</span>
            )}
            <button type="button" className="wl-btn wl-btn--small wl-btn--quiet" aria-expanded={picking} onClick={() => setPicking((p) => !p)}>
              {t('Wählen …')}
            </button>
          </div>
          {picking && (
            <DuePicker
              value={due}
              now={now}
              onApply={(d) => {
                setManual(d);
                setPicking(false);
                textRef.current?.focus();
              }}
              onRemove={due ? () => (setManual(null), setIgnored(split?.matched ?? null), setPicking(false)) : undefined}
              onCancel={() => setPicking(false)}
            />
          )}
          <div className="wl-quick-task__row">
            <span className="wl-quick-task__label">{t('In')}</span>
            <span className="wl-quick-task__target">
              {target ? cardTitle(target) : t('Neue Notiz · {time}', { time: `${formatDue({ at, allDay: true }, now())} ${formatTime(at)}` })}
            </span>
            {target && (
              <button type="button" className="wl-btn wl-btn--small wl-btn--quiet" onClick={() => chooseTarget(null)}>
                {t('Neue Notiz')}
              </button>
            )}
            <button type="button" className="wl-btn wl-btn--small wl-btn--quiet" aria-expanded={choosing} onClick={() => setChoosing((c) => !c)}>
              {t('Notiz wählen …')}
            </button>
          </div>
          {choosing && (
            <div className="wl-quick-task__choose">
              <input
                className="wl-input"
                autoFocus
                aria-label={t('Notiz oder Thema suchen')}
                placeholder={t('Notiz oder Thema suchen …')}
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === 'Enter') {
                    e.preventDefault();
                    if (found[0]) chooseTarget(found[0]);
                  }
                }}
              />
              <ul className="wl-quick-task__list" aria-label={t('Vorschläge')}>
                {found.map((d) => (
                  <li key={d.id}>
                    <button type="button" className="wl-quick-task__option" onClick={() => chooseTarget(d)}>
                      <span>{cardTitle(d)}</span>
                      <span className="wl-card__meta">{d.kind === 'topic' ? t('Thema') : formatDue({ at: d.anchorAt, allDay: true }, now())}</span>
                    </button>
                  </li>
                ))}
                {found.length === 0 && <li className="wl-hint">{t('Nichts gefunden')}</li>}
              </ul>
            </div>
          )}
          {error && (
            <p className="wl-hint wl-hint--error" role="alert">
              {error}
            </p>
          )}
        </div>
        <div className="wl-event-dialog__actions">
          <button type="submit" className="wl-btn wl-btn--primary" disabled={busy || !finalText}>
            {t('Anlegen')}
          </button>
          <button type="button" className="wl-btn wl-btn--quiet" onClick={onClose}>
            {t('Abbrechen')}
          </button>
        </div>
      </form>
    </div>
  );
}
