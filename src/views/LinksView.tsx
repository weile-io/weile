import { useCallback, useEffect, useRef, useState } from 'react';
import type { LinkEdit, SavedLink, WeileApi } from '../api/types';
import { LinkBadge, LinkForm } from '../components/LinkForm';
import { Menu } from '../components/Menu';
import { docLinkStore, documentLabel } from '../editor/docLinkStore';
import { t } from '../i18n';
import { isTyping } from '../lib/keys';
import { fold } from '../lib/people';
import { formatDay, formatTime, localTimeZone } from '../lib/time';
import { bareUrl, bookmarkBlock, fillLink, sameUrl, siteOf, useLookup, webUrl } from '../lib/webLinks';

interface Props {
  api: WeileApi;
  /** Zur Stelle in der Notiz springen. */
  onOpen: (documentId: string, blockId: string) => void;
  onError: (message: string) => void;
  /** Feld beim Öffnen fokussieren (Befehl „Neuer Link“). */
  focusNew?: boolean;
}

const matches = (l: SavedLink, q: string) => {
  const text = fold(`${l.title} ${l.description} ${l.url} ${l.tags.map((x) => `#${x}`).join(' ')} ${documentLabel(l.document)}`);
  return fold(q)
    .split(/\s+/)
    .every((word) => text.includes(word));
};

interface RowProps {
  api: WeileApi;
  link: SavedLink;
  onOpen: Props['onOpen'];
  onError: (message: string) => void;
  /** Nur Links mit diesem Tag zeigen. */
  onTag: (tag: string) => void;
}

function LinkRow({ api, link, onOpen, onError, onTag }: RowProps) {
  const { documentId, blockId, url, title, description, tags } = link;
  const lookup = useLookup(blockId);
  const [mode, setMode] = useState<'shown' | 'edit' | 'delete'>('shown');
  const row = useRef<HTMLLIElement>(null);
  // Nach Bearbeiten und Rückfrage zurück auf die Zeile; den Knopf von eben gibt es nicht mehr.
  const back = () => {
    setMode('shown');
    requestAnimationFrame(() => row.current?.querySelector<HTMLElement>('.wl-link__title')?.focus());
  };
  const attempt = (p: Promise<unknown>) => void p.catch((e) => onError(String(e)));
  const open = () => attempt(api.openLink(url));
  const fetchAgain = () => attempt(fillLink(api, link, true));
  const save = (change: LinkEdit) => {
    back();
    if (Object.keys(change).length) attempt(api.editLink(documentId, blockId, change));
  };
  const name = title || siteOf(url);
  const source = documentLabel(link.document);

  if (mode === 'edit')
    return (
      <li ref={row} className="wl-link wl-link--edit">
        <LinkBadge title={title} />
        <LinkForm blockId={blockId} url={url} value={{ title, description, tags }} onSave={save} onCancel={back} onFetch={fetchAgain} />
      </li>
    );
  if (mode === 'delete')
    return (
      <li ref={row} className="wl-link">
        <LinkBadge title={title} />
        <div className="wl-link__main" role="group" aria-label={t('Link löschen')}>
          <span>{t('„{name}“ löschen? Die Historie von „{source}“ behält den Link.', { name, source })}</span>
          <div className="wl-linkform__actions">
            <button
              type="button"
              className="wl-btn wl-btn--danger"
              onClick={() =>
                api.deleteLink(documentId, blockId).catch((e) => {
                  onError(String(e));
                  back();
                })
              }
            >
              {t('Löschen')}
            </button>
            <button type="button" className="wl-btn" autoFocus onClick={back}>
              {t('Abbrechen')}
            </button>
          </div>
        </div>
      </li>
    );
  return (
    <li ref={row} className="wl-link">
      <LinkBadge title={title} />
      <div className="wl-link__main">
        <button type="button" className="wl-link__title" title={url} onClick={open}>
          {name}
        </button>
        {description && <span className="wl-link__about">{description}</span>}
        <span className="wl-link__meta">
          <span>{title ? siteOf(url) : bareUrl(url)}</span>
          <span>{t('gespeichert {when}', { when: `${formatDay(link.savedAt)}, ${formatTime(link.savedAt)}` })}</span>
          <span>
            {t('in')}{' '}
            <button type="button" className="wl-link__inline" onClick={() => onOpen(documentId, blockId)}>
              {source}
            </button>
          </span>
          {lookup?.loading ? (
            <span role="status">{t('wird abgerufen …')}</span>
          ) : (
            !title && (
              <span title={lookup?.why}>
                {lookup && `${t('Titel nicht abrufbar')}, `}
                <button type="button" className="wl-link__inline" onClick={() => setMode('edit')}>
                  {t('selbst eintragen')}
                </button>
              </span>
            )
          )}
          {tags.map((tag) => (
            <button key={tag} type="button" className="wl-link__tag" aria-label={t('Nur Links mit #{tag} zeigen', { tag })} onClick={() => onTag(tag)}>
              #{tag}
            </button>
          ))}
        </span>
      </div>
      <div className="wl-link__actions">
        <button type="button" className="wl-btn wl-btn--quiet wl-btn--small" aria-label={t('„{name}“ im Browser öffnen', { name })} onClick={open}>
          ↗
        </button>
        <Menu
          label={t('Weitere Aktionen für „{name}“', { name })}
          className="wl-btn wl-btn--quiet wl-btn--small"
          items={[
            { label: t('Bearbeiten'), run: () => setMode('edit') },
            { label: t('Neu abrufen'), run: fetchAgain },
            { label: t('Adresse kopieren'), run: () => attempt(navigator.clipboard.writeText(url)) },
            { label: t('Löschen'), run: () => setMode('delete'), danger: true },
          ]}
        />
      </div>
    </li>
  );
}

/**
 * Alle gespeicherten Links aus Notizen und Themen, neueste zuerst. Ein Feld zum Suchen und Einfügen; Neues kommt ins Thema
 * „Linksammlung“.
 */
export function LinksView({ api, onOpen, onError, focusNew }: Props) {
  const [links, setLinks] = useState<SavedLink[] | null>(null);
  const [query, setQuery] = useState('');
  const [tag, setTag] = useState<string | null>(null);
  const [known, setKnown] = useState<string | null>(null);
  const [reload, setReload] = useState(0);
  const saving = useRef(false);
  const field = useRef<HTMLInputElement>(null);

  // „/“ springt ins Feld (wie in Timeline und Themen).
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === '/' && !e.metaKey && !e.ctrlKey && !e.altKey && !isTyping(e.target) && field.current) {
        e.preventDefault();
        field.current.focus();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, []);

  const changed = useCallback(() => setReload((r) => r + 1), []);
  useEffect(() => api.onDocumentsChanged(changed), [api, changed]);
  useEffect(() => {
    let alive = true;
    api.listLinks().then(
      (list) => {
        if (!alive) return;
        docLinkStore.remember(list.map((l) => l.document));
        setLinks(list);
      },
      (e) => onError(t('Links konnten nicht geladen werden: {e}', { e: String(e) })),
    );
    return () => {
      alive = false;
    };
  }, [api, onError, reload]);

  const add = async (url: string) => {
    if (saving.current) return;
    saving.current = true;
    try {
      const there = (await api.listLinks()).find((l) => sameUrl(l.url, url));
      setTag(null);
      if (there) {
        setQuery(there.url);
        setKnown(there.url);
        return;
      }
      const topic = await api.linkCollection(localTimeZone(), t('Linksammlung'));
      const block = bookmarkBlock(url);
      await api.appendBlocks(topic.id, [block]);
      setQuery('');
      changed();
      fillLink(api, { documentId: topic.id, blockId: block.id, url }).then(changed, (e) => onError(String(e)));
    } catch (e) {
      onError(t('Link konnte nicht gespeichert werden: {e}', { e: String(e) }));
    } finally {
      saving.current = false;
    }
  };

  // Änderungen aus den Zeilen kommen im eigenen Fenster nicht als Meldung zurück.
  const own = useRef<WeileApi>(api);
  if (Object.getPrototypeOf(own.current) !== api) {
    const then = <T,>(p: Promise<T>) => p.then((r) => (changed(), r));
    const wrapped: Pick<WeileApi, 'editLink' | 'deleteLink'> = {
      editLink: (...args) => then(api.editLink(...args)),
      deleteLink: (...args) => then(api.deleteLink(...args)),
    };
    own.current = Object.assign(Object.create(api) as WeileApi, wrapped);
  }

  const typed = query.trim();
  // Jeder Tag, der an einem Link steht; ein gewählter bleibt da, auch wenn es ihn nicht mehr gibt.
  const tags = [...new Set([...(tag ? [tag] : []), ...(links ?? []).flatMap((l) => l.tags)])].sort((a, b) => a.localeCompare(b));
  const shown = (links ?? []).filter((l) => (!tag || l.tags.includes(tag)) && (!typed || sameUrl(l.url, typed) || matches(l, typed)));
  const url = webUrl(typed, true);
  const offer = url && !(links ?? []).some((l) => sameUrl(l.url, url)) ? url : null;

  return (
    <main className="wl-people wl-links" aria-busy={links === null}>
      <div className="wl-people__head">
        <h1 className="wl-trash__title">{t('Links')}</h1>
      </div>
      <div className="wl-search">
        <input
          ref={field}
          type="search"
          className="wl-search__input"
          aria-label={t('Links suchen oder Adresse einfügen')}
          aria-describedby="wl-links-hint"
          placeholder={t('Suchen oder Adresse einfügen …  –  Taste /')}
          autoFocus={focusNew}
          value={query}
          onChange={(e) => {
            setQuery(e.target.value);
            setKnown(null);
          }}
          onPaste={(e) => {
            const pasted = webUrl(e.clipboardData.getData('text/plain'));
            if (!pasted || typed) return;
            e.preventDefault();
            void add(pasted);
          }}
          onKeyDown={(e) => {
            if (e.key === 'Escape' && query) {
              e.stopPropagation();
              setQuery('');
              setKnown(null);
            } else if (e.key === 'Enter' && offer && !e.nativeEvent.isComposing) {
              e.preventDefault();
              void add(offer);
            }
          }}
        />
      </div>
      <p id="wl-links-hint" className="wl-visually-hidden">
        {t('Eine eingefügte Adresse wird sofort gespeichert. Titel und Beschreibung holt Weile von der Seite.')}
      </p>
      {tags.length > 0 && (
        <div className="wl-chips" role="group" aria-label={t('Nach Tag filtern')}>
          {tags.map((x) => (
            <button key={x} type="button" className="wl-link__tag" aria-pressed={x === tag} onClick={() => setTag(x === tag ? null : x)}>
              #{x}
            </button>
          ))}
        </div>
      )}
      {offer && (
        <button type="button" className="wl-people__create" onClick={() => void add(offer)}>
          <span className="wl-links__offer">{t('„{url}“ speichern', { url: bareUrl(offer) })}</span>
          <kbd>Enter</kbd>
        </button>
      )}
      {known && known === query && (
        <p className="wl-hint" role="status">
          {t('Dieser Link ist schon gespeichert.')}
        </p>
      )}
      {links?.length === 0 && !typed && (
        <p className="wl-hint">
          {t('Noch keine Links. Füge oben eine Adresse ein, oder in einer Notiz in eine leere Zeile. Titel und Beschreibung holt Weile von der Seite; beides lässt sich ändern.')}
        </p>
      )}
      {links !== null && shown.length === 0 && (typed || tag) && !offer && <p className="wl-hint">{t('Keine passenden Links.')}</p>}
      <ul className="wl-people__list wl-links__list">
        {shown.map((l) => (
          <LinkRow key={`${l.documentId}/${l.blockId}`} api={own.current} link={l} onOpen={onOpen} onError={onError} onTag={setTag} />
        ))}
      </ul>
    </main>
  );
}
