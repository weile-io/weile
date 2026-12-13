import { useEffect, useState } from 'react';
import type { ContextApi, DocumentMeta, MentionedPerson, NearDocument, ParallelDocument } from '../api/types';
import { docLinkStore, documentLabel, personStore } from '../editor/docLinkStore';
import { useContextMenu } from './ContextMenu';
import { personSubtitle } from '../lib/people';
import { formatDay, formatDelta, formatTime, HOUR } from '../lib/time';
import { TaskBadge } from './TaskBadge';

export const WINDOW_SETTING = 'contextWindowHours';
export const WINDOWS: { hours: number; label: string }[] = [
  { hours: 1, label: '±1 h' },
  { hours: 3, label: '±3 h' },
  { hours: 12, label: '±12 h' },
  { hours: 24, label: '±1 Tag' },
  { hours: 72, label: '±3 Tage' },
  { hours: 168, label: '±1 Woche' },
  { hours: 720, label: '±1 Monat' },
];
export const DEFAULT_WINDOW_HOURS = 12;

interface Props {
  api: ContextApi;
  doc: Pick<DocumentMeta, 'id' | 'anchorAt'>;
  /** Ändert sich nach Speichern/Umdatieren, damit die Abschnitte neu geladen werden. */
  refreshKey: number;
  onOpen: (id: string) => void;
  /** Dokument neben dem aktuellen öffnen (F3); ohne → kein Knopf. */
  onOpenSide?: (id: string) => void;
  onOpenPerson: (id: string) => void;
  /** Rechtsklick: in eigenem Fenster öffnen (nur Desktop). */
  onOpenWindow?: (id: string) => void;
  onError: (message: string) => void;
}

/** Was sich an Firma/Abteilung/Position seit der Ankerzeit geändert hat, z. B. „damals: ACME · Einkauf“. */
export function thenHint(m: MentionedPerson): string | null {
  if (!m.then) return null;
  const now = personSubtitle(m.person);
  const before = personSubtitle(m.then);
  return before !== now ? `damals: ${before || 'ohne Firma'}` : null;
}

/** Ohne Titel steht die Zeit schon in der Meta-Zeile – dann lieber den Textanfang zeigen. */
export const cardTitle = (m: DocumentMeta) =>
  m.title.trim() || (m.snippet ? (m.snippet.length > 60 ? m.snippet.slice(0, 60) + '…' : m.snippet) : documentLabel(m));

const when = (m: DocumentMeta) => `${formatDay(m.anchorAt)} · ${formatTime(m.anchorAt)}`;

/** Seitenleiste im Dokument: zeitlich nah, parallel bearbeitet, Backlinks, erwähnte Personen. */
export function ContextSidebar({ api, doc, refreshKey, onOpen, onOpenSide, onOpenWindow, onOpenPerson, onError }: Props) {
  const menu = useContextMenu();
  const [hours, setHours] = useState<number | null>(null);
  const [near, setNear] = useState<NearDocument[]>([]);
  const [parallel, setParallel] = useState<ParallelDocument[]>([]);
  const [backlinks, setBacklinks] = useState<DocumentMeta[]>([]);
  const [people, setPeople] = useState<MentionedPerson[]>([]);
  const [preview, setPreview] = useState<string | null>(null);

  useEffect(() => {
    api.getSetting<number>(WINDOW_SETTING).then(
      (h) => setHours(WINDOWS.some((w) => w.hours === h) ? (h as number) : DEFAULT_WINDOW_HOURS),
      () => setHours(DEFAULT_WINDOW_HOURS),
    );
  }, [api]);

  useEffect(() => {
    if (hours === null) return;
    let alive = true;
    Promise.all([api.near(doc.id, hours * HOUR), api.parallel(doc.id), api.backlinks(doc.id), api.documentPeople(doc.id)])
      .then(([n, p, b, m]) => {
        if (!alive) return;
        docLinkStore.remember([...n, ...p, ...b]);
        personStore.remember(m.map((x) => x.person));
        setNear(n);
        setParallel(p);
        setBacklinks(b);
        setPeople(m);
      })
      .catch((e) => onError(`Kontext konnte nicht geladen werden: ${String(e)}`));
    return () => {
      alive = false;
    };
  }, [api, doc.id, doc.anchorAt, hours, refreshKey, onError]);

  const pickWindow = (h: number) => {
    setHours(h);
    setPreview(null);
    api.setSetting(WINDOW_SETTING, h).catch(() => {});
  };

  const card = (m: DocumentMeta, meta: string, extra?: string, key = m.id, badges: string[] = []) => {
    const open = preview === key;
    return (
      <li key={key} className={extra ? 'ctx-card ctx-card--shared' : 'ctx-card'}>
        <button
          type="button"
          className="ctx-card__head"
          aria-expanded={open}
          title={onOpenSide ? 'Klick: Vorschau · Doppelklick: öffnen · Strg/⌘+Klick: daneben öffnen' : 'Klick: Vorschau · Doppelklick: öffnen'}
          onClick={(e) => {
            if (onOpenSide && (e.ctrlKey || e.metaKey)) onOpenSide(m.id);
            else setPreview(open ? null : key);
          }}
          onDoubleClick={() => onOpen(m.id)}
          onContextMenu={(e) =>
            menu.open(e, [
              { label: 'Öffnen', run: () => onOpen(m.id) },
              ...(onOpenSide ? [{ label: 'Daneben öffnen', run: () => onOpenSide(m.id) }] : []),
              ...(onOpenWindow ? [{ label: 'In neuem Fenster öffnen', run: () => onOpenWindow(m.id) }] : []),
            ])
          }
        >
          <span className="ctx-card__meta">{meta}</span>
          <span className="ctx-card__title">{cardTitle(m)}</span>
          <TaskBadge meta={m} now={Date.now()} />
          {badges.length > 0 && (
            <span className="ctx-card__badges">
              {badges.map((b) => (
                <span key={b} className="ctx-badge">
                  {b}
                </span>
              ))}
            </span>
          )}
          {extra && <span className="ctx-card__shared">{extra}</span>}
        </button>
        {open && (
          <div className="ctx-card__preview">
            <p>{m.snippet || 'Leer'}</p>
            <div className="ctx-card__actions">
              <button type="button" className="ctx-btn ctx-btn--small" onClick={() => onOpen(m.id)}>
                Öffnen
              </button>
              {onOpenSide && (
                <button type="button" className="ctx-btn ctx-btn--small" title="Neben dem aktuellen Dokument öffnen" onClick={() => onOpenSide(m.id)}>
                  Daneben öffnen
                </button>
              )}
            </div>
          </div>
        )}
      </li>
    );
  };

  // Jedes Dokument nur einmal: was schon weiter oben steht, bekommt dort einen Hinweis statt einer zweiten Karte.
  const nearIds = new Set(near.map((n) => n.id));
  const parallelIds = new Set(parallel.map((p) => p.id));
  const backlinkIds = new Set(backlinks.map((b) => b.id));
  const parallelRest = parallel.filter((p) => !nearIds.has(p.id));
  const backlinkRest = backlinks.filter((b) => !nearIds.has(b.id) && !parallelIds.has(b.id));

  return (
    <aside className="ctx-sidebar" aria-label="Kontext">
      {menu.element}
      <section>
        <div className="ctx-sidebar__row">
          <h2 className="ctx-sidebar__h">Zeitlich nah</h2>
          <select
            className="ctx-window-select"
            aria-label="Zeitfenster"
            value={hours ?? DEFAULT_WINDOW_HOURS}
            onChange={(e) => pickWindow(Number(e.target.value))}
          >
            {WINDOWS.map((w) => (
              <option key={w.hours} value={w.hours}>
                {w.label}
              </option>
            ))}
          </select>
        </div>
        <ul className="ctx-cards">
          {near.map((n) =>
            card(
              n,
              `${when(n)} · ${formatDelta(n.deltaMs)}`,
              n.sharedTags.length || n.sharedPeople.length
                ? `gemeinsam: ${[...n.sharedPeople.map((x) => '@' + x), ...n.sharedTags.map((t) => '#' + t)].join(' ')}`
                : undefined,
              `near-${n.id}`,
              [...(parallelIds.has(n.id) ? ['parallel bearbeitet'] : []), ...(backlinkIds.has(n.id) ? ['verlinkt hierher'] : [])],
            ),
          )}
        </ul>
        {near.length === 0 && <p className="ctx-hint">Nichts in diesem Zeitfenster.</p>}
      </section>
      <section>
        <h2 className="ctx-sidebar__h">Parallel bearbeitet</h2>
        <ul className="ctx-cards">
          {parallelRest.map((p) =>
            card(
              p,
              `bearbeitet ${formatTime(p.from)}${p.to - p.from >= 60_000 ? `–${formatTime(p.to)}` : ''} · ${formatDay(p.from)}`,
              undefined,
              `par-${p.id}`,
              backlinkIds.has(p.id) ? ['verlinkt hierher'] : [],
            ),
          )}
        </ul>
        {parallelRest.length === 0 && (
          <p className="ctx-hint">{parallel.length ? 'Steht schon unter „Zeitlich nah“.' : 'Nichts gleichzeitig bearbeitet.'}</p>
        )}
      </section>
      <section>
        <h2 className="ctx-sidebar__h">Backlinks</h2>
        <ul className="ctx-cards">{backlinkRest.map((b) => card(b, when(b), undefined, `bl-${b.id}`))}</ul>
        {backlinkRest.length === 0 && <p className="ctx-hint">{backlinks.length ? 'Steht schon weiter oben.' : 'Noch keine Backlinks.'}</p>}
      </section>
      <section>
        <h2 className="ctx-sidebar__h">Personen</h2>
        <ul className="ctx-cards">
          {people.map((m) => {
            const hint = thenHint(m);
            return (
              <li key={m.person.id} className="ctx-card">
                <button type="button" className="ctx-card__head" title="Person öffnen" onClick={() => onOpenPerson(m.person.id)}>
                  <span className="ctx-card__title">{m.person.displayName}</span>
                  {personSubtitle(m.person) && <span className="ctx-card__meta">{personSubtitle(m.person)}</span>}
                  {hint && <span className="ctx-card__shared">{hint}</span>}
                </button>
              </li>
            );
          })}
        </ul>
        {people.length === 0 && <p className="ctx-hint">Niemand erwähnt. Mit @ eine Person erwähnen.</p>}
      </section>
    </aside>
  );
}
