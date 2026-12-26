import { useEffect, useRef, useState } from 'react';
import type { DocumentMeta, WeileApi } from '../api/types';
import { t } from '../i18n';
import { docLinkStore, documentLabel, documentWhen } from './docLinkStore';

const SEARCH_DELAY_MS = 150;

interface Props {
  api: Pick<WeileApi, 'suggestDocuments'>;
  /** Vorschläge ohne Suchwort: was zeitlich am nächsten liegt. */
  around: number;
  exclude: string;
  onPick: (doc: DocumentMeta) => void;
  onClose: () => void;
  onError?: (message: string) => void;
}

/** Eine Notiz, ein Thema oder ein Canvas auswählen, um es als Karte einzufügen. */
export function NotePicker({ api, around, exclude, onPick, onClose, onError }: Props) {
  const [query, setQuery] = useState('');
  const [found, setFound] = useState<DocumentMeta[] | null>(null);
  const [active, setActive] = useState(0);
  const failed = useRef(onError);
  failed.current = onError;

  useEffect(() => {
    let alive = true;
    const timer = setTimeout(
      () => {
        api.suggestDocuments(query.trim(), around, exclude).then(
          (docs) => {
            if (!alive) return;
            docLinkStore.remember(docs);
            setFound(docs);
            setActive(0);
          },
          (e) => alive && failed.current?.(t('Suche fehlgeschlagen: {e}', { e: String(e) })),
        );
      },
      query ? SEARCH_DELAY_MS : 0,
    );
    return () => {
      alive = false;
      clearTimeout(timer);
    };
  }, [api, query, around, exclude]);

  const items = found ?? [];
  return (
    <div className="wl-palette__backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="wl-palette" role="dialog" aria-modal="true" aria-label={t('Notiz einfügen')}>
        <input
          autoFocus
          className="wl-palette__input"
          role="combobox"
          aria-expanded="true"
          aria-controls="wl-notepicker-list"
          aria-activedescendant={items[active] ? `wl-notepicker-${items[active].id}` : undefined}
          aria-label={t('Notiz oder Thema suchen')}
          placeholder={t('Notiz oder Thema suchen …')}
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
              e.preventDefault();
              if (items.length) setActive((active + (e.key === 'ArrowDown' ? 1 : -1) + items.length) % items.length);
            } else if (e.key === 'Enter') {
              e.preventDefault();
              if (items[active]) onPick(items[active]);
            } else if (e.key === 'Escape') {
              e.preventDefault();
              e.stopPropagation();
              onClose();
            }
          }}
        />
        <ul id="wl-notepicker-list" className="wl-palette__list" role="listbox" aria-label={t('Vorschläge')}>
          {items.map((d, i) => (
            <li
              key={d.id}
              id={`wl-notepicker-${d.id}`}
              role="option"
              aria-selected={i === active}
              className="wl-palette__item"
              onMouseMove={() => i !== active && setActive(i)}
              onClick={() => onPick(d)}
            >
              <span className="wl-palette__label">{documentLabel(d)}</span>
              <span className="wl-palette__hint">{documentWhen(d)}</span>
            </li>
          ))}
        </ul>
        {found?.length === 0 && <p className="wl-hint wl-palette__empty">{t('Nichts gefunden.')}</p>}
      </div>
    </div>
  );
}
