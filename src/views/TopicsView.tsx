import { useEffect, useRef, useState } from 'react';
import type { TopicSummary, WeileApi } from '../api/types';
import { TaskBadge } from '../components/TaskBadge';
import { docLinkStore, documentLabel } from '../editor/docLinkStore';
import { isTyping } from '../lib/keys';
import { fold } from '../lib/people';
import { localTimeZone, formatDay } from '../lib/time';
import { t, tn } from '../i18n';

interface Props {
  api: WeileApi;
  /** Thema öffnen; `fresh` = gerade angelegt (Cursor in den Text). */
  onOpen: (id: string, fresh?: boolean) => void;
  onError: (message: string) => void;
  /** Such- und Anlegefeld beim Öffnen fokussieren (Befehl „Neues Thema“). */
  focusNew?: boolean;
}

const matches = (m: TopicSummary, q: string) => fold(`${m.title} ${m.snippet}`).includes(fold(q));

/**
 * Themen: Dokumente ohne Zeitpunkt, z. B. allgemeine Notizen zu einem Projekt. Ein Feld zum Suchen
 * und Anlegen (wie bei Personen); zuletzt aktive zuerst.
 */
export function TopicsView({ api, onOpen, onError, focusNew }: Props) {
  const [topics, setTopics] = useState<TopicSummary[] | null>(null);
  const [query, setQuery] = useState('');
  const [reload, setReload] = useState(0);
  const [creating, setCreating] = useState(false);
  const searchRef = useRef<HTMLInputElement>(null);

  // „/“ springt ins Suchfeld (wie in Timeline und Personen).
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === '/' && !e.metaKey && !e.ctrlKey && !e.altKey && !isTyping(e.target) && searchRef.current) {
        e.preventDefault();
        searchRef.current.focus();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, []);

  useEffect(() => api.onDocumentsChanged(() => setReload((r) => r + 1)), [api]);

  useEffect(() => {
    let alive = true;
    api.listTopics().then(
      (list) => {
        if (!alive) return;
        docLinkStore.remember(list);
        setTopics(list);
      },
      (e) => onError(t('Themen konnten nicht geladen werden: {e}', { e: String(e) })),
    );
    return () => {
      alive = false;
    };
  }, [api, onError, reload]);

  const typed = query.trim().replace(/\s+/g, ' ');
  const shown = (topics ?? []).filter((m) => !typed || matches(m, typed));
  const exact = typed ? shown.find((m) => fold(m.title) === fold(typed)) : undefined;
  const offerCreate = typed !== '' && !exact;

  const create = async () => {
    if (creating) return;
    setCreating(true);
    try {
      const m = await api.createTopic(localTimeZone(), typed);
      onOpen(m.id, true);
    } catch (e) {
      onError(t('Thema konnte nicht angelegt werden: {e}', { e: String(e) }));
    } finally {
      setCreating(false);
    }
  };

  // Enter: das genau passende Thema, sonst der erste Treffer, sonst neu anlegen.
  const onEnter = () => {
    const target = exact ?? shown[0];
    if (target) onOpen(target.id);
    else void create();
  };

  return (
    <main className="wl-people wl-topics" aria-busy={topics === null}>
      <div className="wl-people__head">
        <h1 className="wl-trash__title">{t('Themen')}</h1>
      </div>
      <div className="wl-search">
        <input
          ref={searchRef}
          type="search"
          className="wl-search__input"
          aria-label={t('Themen suchen')}
          aria-describedby="wl-topics-hint"
          placeholder={t('Suchen oder neues Thema anlegen …  –  Taste /')}
          autoFocus={focusNew}
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Escape' && query) {
              e.stopPropagation();
              setQuery('');
            } else if (e.key === 'Enter' && typed) {
              e.preventDefault();
              onEnter();
            }
          }}
        />
      </div>
      <p id="wl-topics-hint" className="wl-visually-hidden">
        {t('Enter öffnet das passende Thema oder legt ein neues an.')}
      </p>
      {offerCreate && (
        <button type="button" className="wl-people__create" disabled={creating} onClick={() => void create()}>
          <span>{t('Neues Thema „{name}“ anlegen', { name: typed })}</span>
          {shown.length === 0 && <kbd>Enter</kbd>}
        </button>
      )}
      {topics !== null && shown.length === 0 && !offerCreate && (
        <p className="wl-hint">
          {t(
            'Noch keine Themen. Ein Thema hält fest, was allgemein gilt, z. B. zu einem Projekt: Ziel, Beteiligte, Entscheidungen. Oben einen Namen eingeben; in Notizen verweist du mit @ darauf.',
          )}
        </p>
      )}
      {topics !== null && shown.length === 0 && offerCreate && topics.length > 0 && <p className="wl-hint">{t('Keine passenden Themen.')}</p>}
      <ul className="wl-people__list">
        {shown.map((m) => (
          <li key={m.id}>
            <button type="button" className="wl-entry" onClick={() => onOpen(m.id)}>
              <span className="wl-entry__main">
                <span className="wl-entry__title">{documentLabel(m)}</span>
                <span className="wl-entry__snippet">{m.snippet || ' '}</span>
              </span>
              <span className="wl-topics__meta">
                <TaskBadge meta={m} now={Date.now} />
                <span>
                  {m.mentions === 0 || m.lastMentionAt === null
                    ? t('in keiner Notiz verlinkt')
                    : tn(m.mentions, '1 Notiz, zuletzt {day}', '{n} Notizen, zuletzt {day}', { day: formatDay(m.lastMentionAt) })}
                </span>
              </span>
            </button>
          </li>
        ))}
      </ul>
    </main>
  );
}
