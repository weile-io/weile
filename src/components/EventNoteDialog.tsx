import { useEffect, useId, useMemo, useState } from 'react';
import type { CalendarEvent, WeileApi } from '../api/types';
import { personStore } from '../editor/docLinkStore';
import { eventNoteBlocks, eventTime, looksLikeEmail, matchAttendees, myEmailsOf, normalizeEmail, othersOf, type AttendeeMatch } from '../lib/calendar';
import { emptyPerson, splitName } from '../lib/people';
import { trackSave } from '../lib/pendingSaves';
import { useSettingsReload } from '../lib/settingsReload';
import { formatDay, localTimeZone } from '../lib/time';
import { t } from '../i18n';

interface Props {
  api: WeileApi;
  event: CalendarEvent;
  onCreated: (documentId: string) => void;
  onClose: () => void;
  onError: (message: string) => void;
}

/**
 * Notiz zu einem Termin anlegen: Zeitpunkt = Beginn, Titel = Betreff. Bekannte Teilnehmer
 * (E-Mail oder Name) werden erwähnt; unbekannte lassen sich zum Anlegen ankreuzen.
 */
export function EventNoteDialog({ api, event, onCreated, onClose, onError }: Props) {
  const titleId = useId();
  const [all, setAll] = useState<AttendeeMatch[] | null>(null);
  const [own, setOwn] = useState<string[] | null>(null);
  // Eigene Adressen tauchen nicht auf (man erwähnt sich nicht selbst), auch wenn sie erst jetzt dazukommen.
  const matches = useMemo(() => {
    if (!all || !own) return null;
    const others = new Set(othersOf(event.attendees, own));
    return all.filter((m) => others.has(m.attendee));
  }, [all, own, event]);
  // Teilnehmer: bekannte → erwähnen, unbekannte → anlegen und erwähnen.
  const [picked, setPicked] = useState<Set<AttendeeMatch>>(new Set());
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let alive = true;
    api.listPeople().then(
      (people) => {
        if (!alive) return;
        const m = matchAttendees(event.attendees, people);
        setAll(m);
        // Bekannte sind vorausgewählt, Unbekannte nicht.
        setPicked(new Set(m.filter((x) => x.person)));
      },
      () => alive && setAll(matchAttendees(event.attendees, [])),
    );
    return () => {
      alive = false;
    };
  }, [api, event]);

  const save = useSettingsReload(
    api,
    () => api.sharedSettings().then(myEmailsOf),
    setOwn,
    () => setOwn((o) => o ?? []),
  );

  /** „Das bin ich“: Adresse zu den eigenen nehmen und damit aus der Liste streichen. */
  const markMine = (m: AttendeeMatch) => {
    const address = normalizeEmail(m.attendee.email);
    setOwn((o) => [...(o ?? []), address]);
    save(() => api.setMyEmail(address, true)).catch((e) => {
      setOwn((o) => (o ?? []).filter((x) => x !== address));
      onError(t('Einstellung nicht gespeichert: {e}', { e: String(e) }));
    });
  };

  const toggle = (m: AttendeeMatch) =>
    setPicked((p) => {
      const next = new Set(p);
      if (next.has(m)) next.delete(m);
      else next.add(m);
      return next;
    });

  const create = async () => {
    if (!matches) return;
    setBusy(true);
    try {
      const ids: string[] = [];
      for (const m of matches) {
        if (!picked.has(m)) continue;
        if (m.person) {
          ids.push(m.person.id);
          continue;
        }
        const p = await api.createPerson({
          ...emptyPerson(),
          ...splitName(m.name),
          emails: m.attendee.email ? [{ label: 'Arbeit', value: m.attendee.email }] : [],
        });
        personStore.remember([p]);
        ids.push(p.id);
      }
      const doc = await api.createDocument(localTimeZone(), event.startAt);
      if (event.summary.trim()) await api.setTitle(doc.id, event.summary.trim());
      await api.saveDocument(doc.id, eventNoteBlocks(event, ids));
      await api.linkEventNote(event.calendarId, event.uid, event.instance, doc.id);
      onCreated(doc.id);
    } catch (e) {
      onError(t('Notiz zum Termin konnte nicht angelegt werden: {e}', { e: String(e) }));
      setBusy(false);
    }
  };

  const known = matches?.filter((m) => m.person) ?? [];
  const meta = [formatDay(event.startAt), eventTime(event), event.location.trim(), event.calendarName].filter(Boolean).join(' · ');

  return (
    <div className="wl-palette__backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div
        className="wl-palette wl-help wl-event-dialog"
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        onKeyDown={(e) => {
          if (e.key === 'Escape') {
            e.stopPropagation();
            onClose();
          }
        }}
      >
        <div className="wl-help__head">
          <h2 className="wl-help__title" id={titleId}>
            {event.summary.trim() || t('Termin ohne Titel')}
          </h2>
        </div>
        <p className="wl-event-dialog__meta">{meta}</p>
        {matches === null ? (
          <p className="wl-hint">{t('Teilnehmer werden zugeordnet …')}</p>
        ) : matches.length === 0 ? (
          <p className="wl-hint">{t('Der Termin hat keine Teilnehmer.')}</p>
        ) : (
          <fieldset className="wl-event-dialog__people">
            <legend>{t('In der Notiz erwähnen')}</legend>
            {matches.map((m, i) => (
              <div key={`${m.attendee.email}-${i}`} className="wl-event-dialog__row">
                <label className="wl-event-dialog__person">
                  <input type="checkbox" checked={picked.has(m)} onChange={() => toggle(m)} />
                  <span>
                    <span className="wl-event-dialog__name">{m.person ? m.person.displayName : m.name || m.attendee.email}</span>
                    <span className="wl-card__meta">
                      {m.person ? t('bekannt') : t('neu anlegen')}
                      {m.attendee.email ? ` · ${m.attendee.email}` : ''}
                    </span>
                  </span>
                </label>
                {!m.person && looksLikeEmail(m.attendee.email) && (
                  <button
                    type="button"
                    className="wl-btn wl-btn--small wl-btn--quiet"
                    title={t('Adresse als eigene merken; sie wird bei Terminen nicht mehr vorgeschlagen (Einstellungen → Kalender)')}
                    aria-label={t('{email} ist meine Adresse', { email: m.attendee.email })}
                    onClick={() => markMine(m)}
                  >
                    {t('Das bin ich')}
                  </button>
                )}
              </div>
            ))}
            {known.length < matches.length && <p className="wl-hint">{t('Unbekannte Teilnehmer werden nur angelegt, wenn sie angekreuzt sind.')}</p>}
          </fieldset>
        )}
        <div className="wl-event-dialog__actions">
          <button type="button" className="wl-btn wl-btn--primary" disabled={busy || matches === null} autoFocus onClick={() => void trackSave(create())}>
            {t('Notiz anlegen')}
          </button>
          <button type="button" className="wl-btn wl-btn--quiet" onClick={onClose}>
            {t('Abbrechen')}
          </button>
        </div>
      </div>
    </div>
  );
}
