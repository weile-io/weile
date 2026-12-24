import { useEffect, useRef, useState, useSyncExternalStore } from 'react';
import { clearLost, lostTexts, subscribeSaveState, unsavedTexts, type UnsavedText } from '../lib/pendingSaves';
import { t } from '../i18n';
import { Confirm } from './Confirm';

const plain = (texts: UnsavedText[]) => texts.map(({ title, text }) => [title, text].filter(Boolean).join('\n\n')).join('\n\n---\n\n');

interface Props {
  texts?: () => UnsavedText[];
  onCopied?: (texts: UnsavedText[]) => void;
  /** Bietet nach gescheitertem Kopieren an, den Text zu verwerfen. */
  onDiscard?: (texts: UnsavedText[]) => void;
  /** Es steht noch Text aus: Was mit einem früheren geschah, gilt nicht mehr. */
  open?: boolean;
  /** Neben einem wichtigeren Knopf. */
  quiet?: boolean;
}

/** Kopiert, was sich nicht speichern ließ, mit Titel. Geht das nicht, steht der Text zum Markieren da. */
export function CopyUnsaved({ texts = unsavedTexts, onCopied, onDiscard, open = false, quiet = false }: Props) {
  const [last, setState] = useState<'copied' | 'failed' | 'discarded' | null>(null);
  const state = open && last !== 'failed' ? null : last;
  const end = useRef<HTMLSpanElement>(null);
  useEffect(() => {
    if (state === 'discarded') end.current?.focus(); // den Knopf von eben gibt es nicht mehr
  }, [state]);
  const copy = async () => {
    const given = texts();
    try {
      await navigator.clipboard.writeText(plain(given));
    } catch {
      return setState('failed');
    }
    setState('copied');
    onCopied?.(given);
  };
  return (
    <>
      {state !== 'discarded' && (
        <button type="button" className={quiet ? 'wl-btn' : 'wl-btn wl-btn--primary'} onClick={() => void copy()}>
          {t('Text kopieren')}
        </button>
      )}
      <span ref={end} className="wl-hint" role="status" tabIndex={-1}>
        {state === 'copied' && t('Kopiert.')}
        {state === 'failed' && t('Kopieren ging nicht. Bitte den Text markieren und von Hand kopieren.')}
        {state === 'discarded' && t('Text verworfen.')}
      </span>
      {state === 'failed' && (
        <>
          <textarea className="wl-input wl-textarea wl-unsaved" readOnly rows={5} aria-label={t('Nicht gespeicherter Text')} value={plain(texts())} />
          {onDiscard && (
            <Confirm
              label={t('Text verwerfen')}
              name={t('Text verwerfen bestätigen')}
              question={t('Danach ist dieser Text weg und lässt sich nicht zurückholen.')}
              yes={t('Ja, verwerfen')}
              busy={false}
              onYes={async () => {
                setState('discarded');
                onDiscard(texts());
                return true;
              }}
            />
          )}
        </>
      )}
    </>
  );
}

const useCount = (id: string) => useSyncExternalStore(subscribeSaveState, () => lostTexts(id).length);

/** Wie lange der Text noch da ist: Jedes Fenster hebt nur seinen eigenen auf. */
export const keptText = (inNoteWindow: boolean) =>
  inNoteWindow
    ? t('Deine letzte Eingabe ließ sich nicht speichern. Dieses Fenster hat sie noch, aber nur, bis du es schließt.')
    : t('Deine letzte Eingabe ließ sich nicht speichern. Weile hat sie noch, aber nur bis zum Beenden.');

/** Was beim Verlassen nicht mehr zu speichern war; `null`: nichts. `lost`: Es ist weder kopiert noch verworfen. */
function useLostTexts(id: string) {
  const lost = useCount(id) > 0;
  // Bleibt stehen, wo es kopiert wurde: Ein zweiter Klick leert sonst die Zwischenablage. Anderswo verschwindet es.
  const done = useRef<UnsavedText[] | null>(null);
  if (lost) done.current = null;
  const texts = lost ? lostTexts(id) : done.current;
  const finish = (given: UnsavedText[]) => {
    done.current = given;
    clearLost(given);
  };
  return { lost, copy: texts && <CopyUnsaved open={lost} texts={() => texts} onCopied={finish} onDiscard={finish} /> };
}

/** Neben dem Hinweis, dass die Notiz oder Person endgültig gelöscht ist: Kopiert ist es erledigt. */
export const CopyLost = ({ id }: { id: string }) => useLostTexts(id).copy;

/** Bietet an, was beim Verlassen nicht mehr zu speichern war. `deleting`: Es hält das Löschen auf. */
export function LostText({ id, deleting, inNoteWindow = false }: { id: string; deleting?: boolean; inNoteWindow?: boolean }) {
  const { lost, copy } = useLostTexts(id);
  if (!copy) return null;
  return (
    <div className="wl-notice wl-notice--lost" role={deleting ? 'alert' : 'status'}>
      {lost && (
        <span>
          {keptText(inNoteWindow)} {t('Kopiere den Text, damit er nicht verloren geht.')}
          {deleting && ` ${t('Danach kannst du löschen.')}`}
        </span>
      )}
      {copy}
    </div>
  );
}
