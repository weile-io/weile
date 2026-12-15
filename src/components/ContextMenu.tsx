import { t } from '../i18n';
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import type { MenuItem } from './Menu';

interface Open {
  x: number;
  y: number;
  items: MenuItem[];
}

/**
 * Rechtsklick-Menü. `open` aus einem `onContextMenu` aufrufen; `element` irgendwo rendern.
 * Pfeiltasten wählen, Enter führt aus, Esc / Klick daneben / Scrollen schließen.
 */
export function useContextMenu() {
  const [state, setState] = useState<Open | null>(null);
  const opener = useRef<Element | null>(null);

  const open = useCallback((e: React.MouseEvent, items: MenuItem[]) => {
    if (!items.length) return;
    e.preventDefault(); // nicht das Menü der Webansicht
    e.stopPropagation();
    opener.current = document.activeElement;
    setState({ x: e.clientX, y: e.clientY, items });
  }, []);

  const close = useCallback(() => {
    setState(null);
    const el = opener.current;
    if (el instanceof HTMLElement && el.isConnected) el.focus();
  }, []);

  const element = state ? <ContextMenuList {...state} onClose={close} /> : null;
  return { open, element };
}

function ContextMenuList({ x, y, items, onClose }: Open & { onClose: () => void }) {
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState({ left: x, top: y });

  // Im Fenster halten.
  useLayoutEffect(() => {
    const r = ref.current?.getBoundingClientRect();
    if (!r) return;
    setPos({
      left: Math.max(4, Math.min(x, window.innerWidth - r.width - 4)),
      top: Math.max(4, Math.min(y, window.innerHeight - r.height - 4)),
    });
  }, [x, y]);

  useEffect(() => {
    ref.current?.querySelector<HTMLElement>('[role=menuitem]')?.focus();
    const down = (e: MouseEvent) => {
      if (!ref.current?.contains(e.target as Node)) onClose();
    };
    const away = () => onClose();
    document.addEventListener('mousedown', down);
    window.addEventListener('blur', away);
    window.addEventListener('resize', away);
    document.addEventListener('scroll', away, true);
    return () => {
      document.removeEventListener('mousedown', down);
      window.removeEventListener('blur', away);
      window.removeEventListener('resize', away);
      document.removeEventListener('scroll', away, true);
    };
  }, [onClose]);

  const onKeyDown = (e: React.KeyboardEvent) => {
    const entries = [...(ref.current?.querySelectorAll<HTMLElement>('[role=menuitem]') ?? [])];
    const at = entries.indexOf(document.activeElement as HTMLElement);
    const move = (i: number) => entries[(i + entries.length) % entries.length]?.focus();
    if (e.key === 'Escape' || e.key === 'Tab') {
      e.preventDefault();
      e.stopPropagation();
      onClose();
    } else if (e.key === 'ArrowDown') {
      e.preventDefault();
      move(at + 1);
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      move(at - 1);
    }
  };

  return (
    <div
      ref={ref}
      role="menu"
      aria-label={t('Kontextmenü')}
      className="wl-menu__list wl-contextmenu"
      style={{ left: pos.left, top: pos.top }}
      onKeyDown={onKeyDown}
      onContextMenu={(e) => e.preventDefault()}
    >
      {items.map((item) => (
        <button
          key={item.label}
          type="button"
          role="menuitem"
          tabIndex={-1}
          className={item.danger ? 'wl-menu__item wl-menu__item--danger' : 'wl-menu__item'}
          onClick={() => {
            onClose();
            item.run();
          }}
        >
          <span>{item.label}</span>
          {item.hint && <kbd>{item.hint}</kbd>}
        </button>
      ))}
    </div>
  );
}
