import { useEffect, useRef, useState, type KeyboardEvent } from 'react';
import { t } from '../i18n';

/** Eine gehaltene Eingabetaste drückt nur einmal: Der nächste Knopf unter dem Fokus fragt vielleicht etwas anderes. */
export const pressOnce = (e: KeyboardEvent) => {
  if (e.repeat && e.key === 'Enter') e.preventDefault();
};

/**
 * Knopf, der während `busy` nichts tut, aber den Fokus behält: Einen mit `disabled` verlöre die
 * Tastatur, und nach dem Ende stünde sie am Anfang der Seite.
 */
export function Button({ busy, onClick, className = 'wl-btn wl-btn--small', ...rest }: { busy: boolean; onClick?: () => void } & React.ComponentProps<'button'>) {
  return (
    <button
      type="button"
      {...rest}
      className={className}
      aria-disabled={busy || undefined}
      onKeyDown={pressOnce}
      onClick={(e) => {
        if (busy) e.preventDefault(); // auch kein Absenden des Formulars
        else onClick?.();
      }}
    />
  );
}

interface ConfirmProps {
  /** Beschriftung des Knopfs, der die Rückfrage öffnet. */
  label: string;
  /** Zugänglicher Name der Rückfrage. */
  name: string;
  question: string;
  yes: string;
  busy: boolean;
  /** `true`: gelungen, der Aufrufer setzt den Fokus. */
  onYes: () => Promise<boolean>;
  /** Die Rückfrage geht auf oder zu. */
  onAsk?: (open: boolean) => void;
  /** ID des Texts, um den es geht. */
  describedBy?: string;
}

/** Knopf mit Rückfrage an derselben Stelle. Der Fokus geht auf „Abbrechen“ und danach zurück auf den Knopf. */
export function Confirm({ label, name, question, yes, busy, onYes, onAsk, describedBy }: ConfirmProps) {
  const [open, setOpen] = useState(false);
  const back = useRef(false);
  const opener = useRef<HTMLButtonElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (open) cancel.current?.focus();
    else if (back.current) opener.current?.focus();
    back.current = false;
  }, [open]);
  const close = (refocus: boolean) => {
    back.current = refocus;
    setOpen(false);
    onAsk?.(false);
  };
  return open ? (
    <div
      className="wl-sync__confirm"
      role="group"
      aria-label={name}
      onKeyDown={(e) => {
        if (e.key !== 'Escape') return;
        e.stopPropagation(); // nicht zusätzlich zur Timeline zurück
        if (!busy) close(true);
      }}
    >
      <p className="wl-hint">{question}</p>
      <div className="wl-confirm">
        <Button className="wl-btn wl-btn--small wl-btn--danger" busy={busy} onClick={() => void onYes().then((ok) => close(!ok))}>
          {yes}
        </Button>
        <Button ref={cancel} busy={busy} onClick={() => close(true)}>
          {t('Abbrechen')}
        </Button>
      </div>
    </div>
  ) : (
    <Button
      ref={opener}
      busy={busy}
      aria-describedby={describedBy}
      onClick={() => {
        setOpen(true);
        onAsk?.(true);
      }}
    >
      {label}
    </Button>
  );
}
