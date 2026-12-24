import { useEffect, useId, useRef, useState, useSyncExternalStore } from 'react';
import type { QuitWindow } from '../api/types';
import { t } from '../i18n';
import { anythingOpen, canRetry, clearCopied, openTexts, retryAll, subscribeSaveState, type UnsavedText } from '../lib/pendingSaves';
import { RETRY_MS } from '../lib/quit';
import { pressOnce } from './Confirm';
import { CopyUnsaved } from './CopyUnsaved';

interface Props {
  /** Nur Fenster, in denen etwas offen ist. Leer: Inzwischen ist alles gespeichert. */
  windows: QuitWindow[];
  /** Es geht um dieses Notizfenster, nicht um ganz Weile. */
  closing?: boolean;
  onAnyway: () => void;
  onCancel: () => void;
}

/** Eine Zeile je Text: womit man ihn wiedererkennt. */
function Item({ title, text }: UnsavedText) {
  const start = text.trim().replace(/\s+/g, ' ');
  return (
    <li>
      <strong>{title.trim() || t('Notiz ohne Titel')}</strong>
      {start && <span> {start.length > 90 ? `${start.slice(0, 90)}…` : start}</span>}
    </li>
  );
}

/** Beenden oder Schließen, obwohl etwas nicht gespeichert ist: Der Fokus steht auf „Abbrechen“, und dort endet auch Escape. */
export function UnsavedQuestion({ windows, closing = false, onAnyway, onCancel: cancelled }: Props) {
  const id = useId();
  const root = useRef<HTMLDivElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const saved = windows.length === 0;
  const texts = windows.flatMap((w) => w.texts);
  // Auch was inzwischen gespeichert ist, bleibt zu kopieren: Der Knopf verschwände sonst unter dem Mauszeiger.
  const [first] = useState(texts);
  const copyable = texts.length ? texts : first;
  useEffect(() => cancel.current?.focus(), []);
  // Was kopiert ist und sonst nirgends mehr steht, muss danach nicht noch einmal gefragt werden. Hier bleibt es stehen.
  const copied = useRef<UnsavedText[]>([]);
  const onCancel = () => {
    clearCopied(copied.current);
    cancelled();
  };
  const name = (w: QuitWindow) =>
    closing ? t('Dieses Fenster') : w.main ? t('Das Hauptfenster') : w.title ? t('Das Fenster „{title}“', { title: w.title }) : t('Ein Notizfenster');
  return (
    <div className="wl-palette__backdrop">
      <div
        ref={root}
        className="wl-palette wl-help wl-close-question wl-unsaved-question"
        role="alertdialog"
        aria-modal="true"
        aria-labelledby={`${id}-title`}
        aria-describedby={`${id}-text`}
        onKeyDown={(e) => {
          if (e.key === 'Escape') {
            e.stopPropagation();
            onCancel();
          }
          if (e.key !== 'Tab') return;
          // Darunter liegt vielleicht noch ein Dialog; der Fokus bleibt in diesem.
          const all = [...root.current!.querySelectorAll<HTMLElement>('button, textarea')];
          const at = all.indexOf(document.activeElement as HTMLElement);
          e.preventDefault();
          all[(at + (e.shiftKey ? -1 : 1) + all.length) % all.length]?.focus();
        }}
      >
        <h2 id={`${id}-title`} className="wl-help__title">
          {saved ? t('Jetzt ist alles gespeichert') : t('Nicht alles ist gespeichert')}
        </h2>
        <div id={`${id}-text`} aria-live="polite">
          {texts.length > 0 && (
            <ul className="wl-unsaved-question__list">
              {texts.map((x, i) => (
                <Item key={i} {...x} />
              ))}
            </ul>
          )}
          {windows
            .filter((w) => !w.texts.length)
            .map((w, i) => (
              <p key={i} className="wl-hint">
                {w.answered
                  ? t('{window} speichert noch, oder es ging nicht.', { window: name(w) })
                  : t('{window} antwortet nicht. Vielleicht steht dort Text, der nicht gespeichert ist.', { window: name(w) })}
              </p>
            ))}
          <p className="wl-hint">
            {saved
              ? closing
                ? t('Du kannst das Fenster schließen, ohne dass etwas verloren geht.')
                : t('Du kannst Weile beenden, ohne dass etwas verloren geht.')
              : closing
                ? t('Schließt du das Fenster jetzt, geht das verloren.')
                : t('Beendest du Weile jetzt, geht das verloren.')}
            {windows.some((w) => w.retrying) && ` ${t('Weile versucht weiter, es zu speichern.')}`}
            {!saved && texts.length > 0 && ` ${t('Du kannst den Text auch kopieren und woanders einfügen.')}`}
          </p>
        </div>
        <div className="wl-close-question__actions">
          {copyable.length > 0 && <CopyUnsaved texts={() => copyable} onCopied={(given) => (copied.current = given)} quiet />}
          <button type="button" className={saved ? 'wl-btn wl-btn--primary' : 'wl-btn wl-btn--danger'} onKeyDown={pressOnce} onClick={onAnyway}>
            {saved ? (closing ? t('Schließen') : t('Beenden')) : closing ? t('Trotzdem schließen') : t('Trotzdem beenden')}
          </button>
          <button ref={cancel} type="button" className={saved ? 'wl-btn' : 'wl-btn wl-btn--primary'} data-safe onKeyDown={pressOnce} onClick={onCancel}>
            {t('Abbrechen')}
          </button>
        </div>
      </div>
    </div>
  );
}

/** Dieses Notizfenster soll zugehen, hat aber noch etwas, das nicht gespeichert ist. Solange gefragt wird, wird es weiter versucht. */
export function CloseUnsaved({ onAnyway, onCancel }: Pick<Props, 'onAnyway' | 'onCancel'>) {
  const now = useSyncExternalStore(subscribeSaveState, () => JSON.stringify(anythingOpen() ? [openTexts(), canRetry()] : null));
  useEffect(() => {
    let timer: ReturnType<typeof setTimeout>;
    const again = () => {
      timer = setTimeout(() => void retryAll().then(() => anythingOpen() && again()), RETRY_MS);
    };
    again();
    return () => clearTimeout(timer);
  }, []);
  const open = JSON.parse(now) as [UnsavedText[], boolean] | null;
  return <UnsavedQuestion closing windows={open ? [{ main: false, title: '', answered: true, texts: open[0], retrying: open[1] }] : []} onAnyway={onAnyway} onCancel={onCancel} />;
}
