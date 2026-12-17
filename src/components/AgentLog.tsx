import { useCallback, useEffect, useState } from 'react';
import type { AgentLogEntry, AgentLogRef, WeileApi } from '../api/types';
import { t, tn } from '../i18n';
import { documentLabel } from '../editor/docLinkStore';
import { formatDay, formatTime } from '../lib/time';

/** So viele Einträge zeigt das Protokoll zuerst; „Ältere anzeigen“ lädt jeweils so viele dazu. */
const PAGE = 50;
/** So viele Verweise je Eintrag, bevor „+N weitere“ den Rest aufklappt. */
const REFS_SHOWN = 6;

/** Lesbare Namen der Werkzeuge; der technische Name steht im Tooltip. */
/** Werkzeuge, die etwas anlegen oder ändern. */
const WRITES = new Set(['create_note', 'create_topic', 'create_person', 'update_task', 'append_to_note']);

function toolLabel(tool: string): string {
  switch (tool) {
    case 'search_notes':
      return t('Notizen durchsucht');
    case 'list_notes':
      return t('Notizen im Zeitraum aufgelistet');
    case 'list_topics':
      return t('Themen aufgelistet');
    case 'list_tasks':
      return t('Aufgaben aufgelistet');
    case 'list_tags':
      return t('Tags aufgelistet');
    case 'read_note':
      return t('Dokument gelesen');
    case 'context_around':
      return t('Zeitlichen Kontext abgefragt');
    case 'note_history':
      return t('Historie abgefragt');
    case 'create_note':
      return t('Notiz angelegt');
    case 'create_topic':
      return t('Thema angelegt');
    case 'update_task':
      return t('Aufgabe geändert');
    case 'append_to_note':
      return t('Text an Dokument angehängt');
    case 'search_people':
      return t('Personen gesucht');
    case 'read_person':
      return t('Person gelesen');
    case 'create_person':
      return t('Person angelegt');
    default:
      return tool;
  }
}

/** Angaben des Aufrufs kurz: `query: „watt“ · limit: 5`; leere Angaben fallen weg. */
export function argsText(json: string): string {
  let parsed: unknown;
  try {
    parsed = JSON.parse(json);
  } catch {
    return json;
  }
  if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) return '';
  return Object.entries(parsed as Record<string, unknown>)
    .filter(([, v]) => v !== null && v !== undefined && v !== '')
    .map(([k, v]) => {
      const value = typeof v === 'string' ? `„${v.length > 60 ? `${v.slice(0, 60)}…` : v}“` : JSON.stringify(v);
      return `${k}: ${value}`;
    })
    .join(' · ');
}

function refLabel(r: AgentLogRef): string {
  if (r.kind === 'person') return r.label.trim() || t('Ohne Namen');
  return documentLabel({ title: r.label, kind: r.kind, anchorAt: r.anchorAt ?? 0 });
}

function refNote(r: AgentLogRef): string | null {
  if (r.private) return t('privat, nur die ID');
  if (r.deleted) return t('im Papierkorb');
  if (r.kind === 'topic') return t('Thema');
  if (r.kind === 'person') return t('Person');
  return null;
}

function Entry({ entry, onOpen }: { entry: AgentLogEntry; onOpen?: (ref: AgentLogRef) => void }) {
  const [all, setAll] = useState(false);
  const args = argsText(entry.args);
  const refs = all ? entry.refs : entry.refs.slice(0, REFS_SHOWN);
  const more = entry.refs.length - refs.length;
  return (
    <li className="wl-agentlog__entry">
      <div className="wl-agentlog__head">
        <time className="wl-agentlog__time" dateTime={new Date(entry.at).toISOString()}>
          {formatDay(entry.at)} · {formatTime(entry.at)}
        </time>
        <span className="wl-agentlog__tool" title={entry.tool}>
          {toolLabel(entry.tool)}
        </span>
        {!entry.ok && <span className="wl-agentlog__failed">{t('abgelehnt oder fehlgeschlagen')}</span>}
      </div>
      {args && <div className="wl-agentlog__args">{args}</div>}
      {entry.refs.length > 0 && (
        <div className="wl-agentlog__refs">
          <span className="wl-hint">
            {WRITES.has(entry.tool)
              ? tn(entry.refs.length, 'Betrifft (1):', 'Betrifft ({n}):')
              : tn(entry.refs.length, 'Erhalten (1):', 'Erhalten ({n}):')}
          </span>
          {refs.map((r) => {
            const note = refNote(r);
            const label = (
              <>
                {refLabel(r)}
                {note && (
                  <>
                    {' '}
                    <span className="wl-agentlog__refnote">({note})</span>
                  </>
                )}
              </>
            );
            return onOpen && !r.deleted ? (
              <button key={r.id} type="button" className="wl-agentlog__ref" onClick={() => onOpen(r)}>
                {label}
              </button>
            ) : (
              <span key={r.id} className="wl-agentlog__ref wl-agentlog__ref--plain">
                {label}
              </span>
            );
          })}
          {more > 0 && (
            <button type="button" className="wl-btn wl-btn--small" onClick={() => setAll(true)}>
              {tn(more, '+1 weiterer', '+{n} weitere')}
            </button>
          )}
        </div>
      )}
    </li>
  );
}

/**
 * Zugriffsprotokoll der KI-Agenten: welches Werkzeug wann aufgerufen wurde und welche Dokumente
 * und Personen der Agent dabei bekommen hat. Lädt bei jedem neuen Aufruf neu.
 */
export function AgentLog({ api, onOpen }: { api: WeileApi; onOpen?: (ref: AgentLogRef) => void }) {
  const [entries, setEntries] = useState<AgentLogEntry[] | null>(null);
  const [limit, setLimit] = useState(PAGE);
  const [confirm, setConfirm] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);

  const load = useCallback(() => {
    api.agentLog(limit).then(setEntries, (e) => setFailure(String(e)));
  }, [api, limit]);
  useEffect(() => {
    load();
    return api.onAgentActivity(load);
  }, [api, load]);

  const clear = async () => {
    setConfirm(false);
    try {
      await api.clearAgentLog();
      load();
    } catch (e) {
      setFailure(String(e));
    }
  };

  return (
    <section className="wl-agentlog" aria-label={t('Zugriffsprotokoll')}>
      <h4 className="wl-help__subtitle">{t('Zugriffsprotokoll')}</h4>
      <p className="wl-hint">
        {t(
          'Was KI-Agenten aufgerufen haben und welche Dokumente und Personen sie dabei erhalten haben. Gespeichert werden nur Verweise, keine Inhalte; Einträge bleiben 90 Tage.',
        )}
      </p>
      {entries !== null && entries.length === 0 && <p className="wl-hint">{t('Noch keine Zugriffe.')}</p>}
      {entries !== null && entries.length > 0 && (
        <>
          <ol className="wl-agentlog__list">
            {entries.map((e) => (
              <Entry key={e.id} entry={e} onOpen={onOpen} />
            ))}
          </ol>
          <div className="wl-help__quickstate">
            {entries.length >= limit && (
              <button type="button" className="wl-btn wl-btn--small" onClick={() => setLimit((l) => l + PAGE * 2)}>
                {t('Ältere anzeigen')}
              </button>
            )}
            {confirm ? (
              <>
                <button type="button" className="wl-btn wl-btn--small wl-btn--danger" onClick={() => void clear()}>
                  {t('Ja, Protokoll leeren')}
                </button>
                <button type="button" className="wl-btn wl-btn--small" onClick={() => setConfirm(false)}>
                  {t('Abbrechen')}
                </button>
              </>
            ) : (
              <button type="button" className="wl-btn wl-btn--small" onClick={() => setConfirm(true)}>
                {t('Protokoll leeren')}
              </button>
            )}
          </div>
        </>
      )}
      {failure && <p className="wl-hint wl-hint--error">{failure}</p>}
    </section>
  );
}
