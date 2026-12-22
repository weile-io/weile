import { useEffect, useRef, useState } from 'react';
import type { SyncPairing as Pairing } from '../api/types';
import { count } from '../lib/sync';
import { t, tn } from '../i18n';

interface DialogProps {
  title: string;
  /** Esc; fehlt es, tut Esc nichts. */
  onEsc?: () => void;
  children: React.ReactNode;
}

/**
 * Dialog über allem, auch über anderen Dialogen. Den Fokus bekommt die Überschrift, nie ein Knopf: Er kann
 * mitten im Tippen erscheinen. Danach geht der Fokus dorthin zurück, wo er war.
 */
export function SyncDialog({ title, onEsc, children }: DialogProps) {
  const heading = useRef<HTMLHeadingElement>(null);
  // Schon beim ersten Rendern merken: `inert` an der App darunter nimmt ihr danach den Fokus.
  const [before] = useState(() => document.activeElement);
  useEffect(
    () => () => {
      if (before instanceof HTMLElement && before.isConnected) before.focus();
    },
    [before],
  );
  useEffect(() => heading.current?.focus(), [title]);
  return (
    <div className="wl-palette__backdrop">
      <div
        className="wl-palette wl-help wl-connect"
        role="dialog"
        aria-modal="true"
        aria-label={title}
        onKeyDown={(e) => {
          if (e.key !== 'Escape') return;
          e.stopPropagation();
          onEsc?.();
        }}
      >
        <h2 ref={heading} tabIndex={-1} className="wl-help__title">
          {title}
        </h2>
        {children}
      </div>
    </div>
  );
}

interface Props {
  pairing: Pairing;
  /** Notizen auf diesem Gerät. */
  documents: number;
  onAnswer: (ok: boolean) => void;
  /** Nach der eigenen Bestätigung: abbrechen, wenn die Verbindung hier begann. */
  onCancel: () => void;
  /** Nach der eigenen Bestätigung: nicht mehr zusehen, wenn sie dort begann. */
  onHide: () => void;
}

/** „Steht auf dem anderen Gerät derselbe Code?“, auf beiden Geräten. */
export function SyncPairing({ pairing, documents, onAnswer, onCancel, onHide }: Props) {
  const name = { name: pairing.name };
  // Beide sagen, was folgt: die letzte Gelegenheit, eine falsche Richtung zu bemerken.
  const next = !pairing.joining
    ? t('Danach werden die Stände beider Geräte zusammengeführt. Ersetzt wird nichts.')
    : pairing.incoming
      ? t('Danach übernimmt „{name}“ die Bibliothek dieses Geräts. Die Notizen hier bleiben, die auf „{name}“ werden ersetzt.', name)
      : documents === 0
        ? t('Danach übernimmt dieses Gerät die Bibliothek von „{name}“. Notizen gibt es hier noch keine.', name)
        : tn(
            documents,
            'Danach wird die {n} Notiz auf diesem Gerät durch die Bibliothek von „{name}“ ersetzt.',
            'Danach werden die {n} Notizen auf diesem Gerät durch die Bibliothek von „{name}“ ersetzt.',
            { ...name, n: count(documents) },
          );
  return (
    <SyncDialog title={t('Steht auf „{name}“ derselbe Code?', name)}>
      <p className="wl-connect__code" aria-label={t('Code {code}', { code: [...pairing.code].join(' ') })} role="img">
        {pairing.code.slice(0, 3)} {pairing.code.slice(3)}
      </p>
      <p>{next}</p>
      {pairing.confirmed ? (
        <>
          <p role="status">{t('Hier bestätigt. Jetzt fehlt noch die Bestätigung auf „{name}“.', name)}</p>
          <div className="wl-connect__actions">
            {pairing.incoming ? (
              <button type="button" className="wl-btn" onClick={onHide}>
                {t('Schließen')}
              </button>
            ) : (
              <button type="button" className="wl-btn" onClick={onCancel}>
                {t('Abbrechen')}
              </button>
            )}
          </div>
        </>
      ) : (
        <>
          <p className="wl-hint">{t('Für den Vergleich sind zwei Minuten Zeit. Zeigen die Geräte verschiedene Codes, brich ab.')}</p>
          <div className="wl-connect__actions">
            <button type="button" className="wl-btn" onClick={() => onAnswer(false)}>
              {t('Nein, abbrechen')}
            </button>
            <button type="button" className="wl-btn wl-btn--primary" onClick={() => onAnswer(true)}>
              {t('Stimmt überein')}
            </button>
          </div>
        </>
      )}
    </SyncDialog>
  );
}
