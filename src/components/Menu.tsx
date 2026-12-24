import { useEffect, useId, useRef, useState } from 'react';

export interface MenuItem {
  label: string;
  run: () => void;
  /** Kurzer Hinweis rechts, z. B. ein Tastenkürzel. */
  hint?: string;
  /** Zusatz rechts, der nie gekürzt wird. */
  note?: string;
  danger?: boolean;
}

interface Props {
  /** Zugänglicher Name des Knopfs, z. B. „Weitere Aktionen“. */
  label: string;
  items: MenuItem[];
  /** Sichtbarer Inhalt des Knopfs (Standard: „…“). */
  children?: React.ReactNode;
  className?: string;
}

/**
 * Knopf mit aufklappendem Menü. Pfeiltasten wählen, Enter führt aus, Esc und Klick außerhalb schließen;
 * danach steht der Fokus wieder auf dem Knopf.
 */
export function Menu({ label, items, children = '…', className = 'wl-btn wl-btn--quiet' }: Props) {
  const [open, setOpen] = useState(false);
  const button = useRef<HTMLButtonElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const id = useId();

  const close = (refocus = true) => {
    setOpen(false);
    if (refocus) button.current?.focus();
  };

  useEffect(() => {
    if (!open) return;
    list.current?.querySelector<HTMLElement>('[role=menuitem]')?.focus();
    const onDown = (e: MouseEvent) => {
      const t = e.target as Node;
      if (!list.current?.contains(t) && !button.current?.contains(t)) setOpen(false);
    };
    document.addEventListener('mousedown', onDown);
    return () => document.removeEventListener('mousedown', onDown);
  }, [open]);

  const onKeyDown = (e: React.KeyboardEvent) => {
    const entries = [...(list.current?.querySelectorAll<HTMLElement>('[role=menuitem]') ?? [])];
    const at = entries.indexOf(document.activeElement as HTMLElement);
    const move = (i: number) => entries[(i + entries.length) % entries.length]?.focus();
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation(); // nicht zusätzlich zur Timeline zurück
      close();
    } else if (e.key === 'ArrowDown') {
      e.preventDefault();
      move(at + 1);
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      move(at - 1);
    } else if (e.key === 'Home') {
      e.preventDefault();
      move(0);
    } else if (e.key === 'End') {
      e.preventDefault();
      move(-1);
    } else if (e.key === 'Tab') {
      close(false);
    }
  };

  return (
    <span className="wl-menu">
      <button
        ref={button}
        type="button"
        className={className}
        aria-label={label}
        title={label}
        aria-haspopup="menu"
        aria-expanded={open}
        aria-controls={open ? id : undefined}
        onClick={() => setOpen((o) => !o)}
      >
        {children}
      </button>
      {open && (
        <div ref={list} id={id} role="menu" aria-label={label} className="wl-menu__list" onKeyDown={onKeyDown}>
          {items.map((item, i) => (
            <button
              key={i}
              type="button"
              role="menuitem"
              tabIndex={-1}
              className={item.danger ? 'wl-menu__item wl-menu__item--danger' : 'wl-menu__item'}
              onClick={() => {
                close();
                item.run();
              }}
            >
              <span>{item.label}</span>
              {item.note && <span className="wl-menu__note">{item.note}</span>}
              {item.hint && <kbd>{item.hint}</kbd>}
            </button>
          ))}
        </div>
      )}
    </span>
  );
}
