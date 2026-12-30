import { useEffect, useId, useRef, useState } from 'react';
import type { LinkEdit } from '../api/types';
import { t } from '../i18n';
import { tagList } from '../lib/blocks';
import { registerDraft } from '../lib/pendingSaves';
import { bareUrl, linkHost, useLookup } from '../lib/webLinks';

interface Props {
  blockId: string;
  url: string;
  value: Required<LinkEdit>;
  /** Nur was geändert wurde: Der Abruf kann den Rest inzwischen eingetragen haben. */
  onSave: (change: LinkEdit) => void;
  onCancel: () => void;
  onFetch: () => void;
}

/** Wie `tools::PRIVATE_TAGS` in `weile-mcp`. */
const PRIVATE = ['privat', 'private'];

/** Was als Tags eingetippt wurde: durch Kommas, Leerzeichen oder `#` getrennt. */
const typedTags = (text: string) => tagList(text.split(/[\s,#]+/));

/** Titel, Beschreibung und Tags eines gespeicherten Links ändern. Enter speichert, Esc bricht ab. */
export function LinkForm({ blockId, url, value, onSave, onCancel, onFetch }: Props) {
  const id = useId();
  const [typed, setTyped] = useState<{ title?: string; description?: string; tags?: string }>({});
  const [known, setKnown] = useState<string[]>([]);
  useEffect(() => {
    let alive = true;
    linkHost.api?.allTags().then((all) => alive && setKnown(all.map(([tag]) => tag)), () => {});
    return () => {
      alive = false;
    };
  }, []);
  const tagField = useRef<HTMLInputElement>(null);
  const lookup = useLookup(blockId);
  const draft = useRef(typed);
  draft.current = typed;
  useEffect(
    () =>
      registerDraft(() => {
        const text = [draft.current.title, draft.current.description, draft.current.tags].filter(Boolean).join('\n');
        return text ? { title: t('Link'), text } : null;
      }),
    [],
  );
  const tagText = typed.tags ?? value.tags.join(', ');
  const tags = typed.tags === undefined ? value.tags : typedTags(typed.tags);
  // Vorschläge zum letzten, noch halben Wort; davor die häufigsten.
  const half = /[\s,#]$/.test(tagText) || typed.tags === undefined ? '' : (tags[tags.length - 1] ?? '');
  const suggested = known.filter((tag) => !tags.includes(tag) && tag.includes(half)).slice(0, 6);
  const addTag = (tag: string) => {
    setTyped({ ...typed, tags: `${[...(half ? tags.slice(0, -1) : tags), tag].join(', ')}, ` });
    tagField.current?.focus();
  };
  const tidy = (s: string | undefined) => s?.replace(/\s+/g, ' ').trim();
  const save = () => {
    const change: LinkEdit = {};
    for (const key of ['title', 'description'] as const) {
      const v = tidy(typed[key]);
      if (v !== undefined && v !== value[key]) change[key] = v;
    }
    if (typed.tags !== undefined && tags.join() !== value.tags.join()) change.tags = tags;
    onSave(change);
  };
  const onKeyDown = (e: React.KeyboardEvent) => {
    e.stopPropagation(); // nicht zusätzlich zur Timeline zurück, und nichts davon in den Editor
    if (e.nativeEvent.isComposing) return;
    if (e.key === 'Enter' && !(e.target instanceof HTMLButtonElement)) {
      e.preventDefault();
      save();
    } else if (e.key === 'Escape') {
      e.preventDefault();
      onCancel();
    }
  };
  return (
    <div className="wl-linkform" role="group" aria-label={t('Link bearbeiten')} onKeyDown={onKeyDown} onMouseDown={(e) => e.stopPropagation()}>
      <div className="wl-field">
        <label className="wl-label" htmlFor={`${id}-title`}>
          {t('Titel')}
        </label>
        <input id={`${id}-title`} className="wl-input" autoFocus value={typed.title ?? value.title} onChange={(e) => setTyped({ ...typed, title: e.target.value })} />
      </div>
      <div className="wl-field">
        <label className="wl-label" htmlFor={`${id}-about`}>
          {t('Beschreibung')}
        </label>
        <textarea id={`${id}-about`} className="wl-input wl-textarea" rows={2} value={typed.description ?? value.description} onChange={(e) => setTyped({ ...typed, description: e.target.value })} />
      </div>
      <div className="wl-field">
        <label className="wl-label" htmlFor={`${id}-tags`}>
          {t('Tags')}
        </label>
        <input
          ref={tagField}
          id={`${id}-tags`}
          className="wl-input"
          autoCapitalize="off"
          placeholder={t('z. B. verein, rezepte')}
          value={tagText}
          onChange={(e) => setTyped({ ...typed, tags: e.target.value })}
        />
        {suggested.length > 0 && (
          <div className="wl-chips" role="group" aria-label={t('Vorhandene Tags')}>
            {suggested.map((tag) => (
              <button key={tag} type="button" className="wl-link__tag" onClick={() => addTag(tag)}>
                #{tag}
              </button>
            ))}
          </div>
        )}
        {tags.some((x) => PRIVATE.includes(x)) && (
          <span className="wl-hint" role="status">
            {t('Damit bleibt für Agenten die ganze Notiz verborgen, in der dieser Link steht.')}
          </span>
        )}
      </div>
      <span className="wl-hint wl-link__url">{bareUrl(url)}</span>
      {lookup && !lookup.loading && (
        <span className="wl-hint wl-hint--error" role="status">
          {lookup.why}
        </span>
      )}
      <div className="wl-linkform__actions">
        <button type="button" className="wl-btn wl-btn--primary" onClick={save}>
          {t('Fertig')}
        </button>
        <button
          type="button"
          className="wl-btn"
          disabled={lookup?.loading}
          onClick={() => {
            setTyped({ tags: typed.tags });
            onFetch();
          }}
        >
          {lookup?.loading ? t('wird abgerufen …') : t('Von der Seite neu abrufen')}
        </button>
        <button type="button" className="wl-btn wl-btn--quiet" onClick={onCancel}>
          {t('Abbrechen')}
        </button>
      </div>
    </div>
  );
}

/** Anfangsbuchstabe der Seite; ohne Titel ein Fragezeichen. */
export function LinkBadge({ title }: { title: string }) {
  const letter = title.match(/[\p{L}\d]/u)?.[0];
  return (
    <span className={letter ? 'wl-link__badge' : 'wl-link__badge wl-link__badge--none'} aria-hidden="true">
      {letter ?? '?'}
    </span>
  );
}
