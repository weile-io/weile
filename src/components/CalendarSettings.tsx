import { useEffect, useState } from 'react';
import type { Calendar, WeileApi } from '../api/types';
import { formatDay, formatTime } from '../lib/time';
import { t } from '../i18n';

/** Nur Schema und Host zeigen: der Rest einer ICS-Adresse ist oft ein geheimer Schlüssel. */
export function maskUrl(url: string): string {
  try {
    const u = new URL(url);
    return `${u.protocol}//${u.host}/…`;
  } catch {
    return '…';
  }
}

/** Einstellungen → Kalender: Abos per ICS-URL hinzufügen, umbenennen, entfernen, abrufen. */
export function CalendarSettings({ api }: { api: WeileApi }) {
  const [calendars, setCalendars] = useState<Calendar[] | null>(null);
  const [name, setName] = useState('');
  const [url, setUrl] = useState('');
  const [busy, setBusy] = useState<'add' | 'refresh' | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [confirmRemove, setConfirmRemove] = useState<string | null>(null);
  const [renaming, setRenaming] = useState<{ id: string; name: string } | null>(null);

  useEffect(() => {
    const load = () =>
      api.listCalendars().then(
        (c) => setCalendars(c),
        (e) => setFailure(String(e)),
      );
    void load();
    return api.onCalendarChanged(() => void load());
  }, [api]);

  const run = async (what: 'add' | 'refresh' | null, f: () => Promise<void>) => {
    setFailure(null);
    setBusy(what);
    try {
      await f();
    } catch (e) {
      setFailure(String(e));
    } finally {
      setBusy(null);
    }
  };

  const add = () =>
    run('add', async () => {
      await api.addCalendar(name, url);
      setName('');
      setUrl('');
      setCalendars(await api.listCalendars());
    });

  const refresh = () => run('refresh', async () => setCalendars(await api.refreshCalendars()));

  const remove = (id: string) =>
    run(null, async () => {
      await api.removeCalendar(id);
      setConfirmRemove(null);
      setCalendars(await api.listCalendars());
    });

  const rename = () =>
    renaming &&
    run(null, async () => {
      await api.renameCalendar(renaming.id, renaming.name);
      setRenaming(null);
      setCalendars(await api.listCalendars());
    });

  return (
    <section className="wl-help__quick" aria-label={t('Kalender-Abos')}>
      <h3 className="wl-help__subtitle">{t('Kalender-Abos')}</h3>
      <p className="wl-hint">
        {t('Termine eines Kalenders erscheinen blass in der Timeline; ein Klick legt eine Notiz dazu an. Weile liest nur, es ändert den Kalender nicht. Abgerufen wird beim Start, alle 30 Minuten und mit „Jetzt abrufen“.')}
      </p>
      {calendars && calendars.length > 0 && (
        <ul className="wl-calendars">
          {calendars.map((c) => (
            <li key={c.id} className="wl-calendar">
              <div className="wl-calendar__head">
                {renaming?.id === c.id ? (
                  <input
                    className="wl-input"
                    aria-label={t('Name des Kalenders')}
                    value={renaming.name}
                    autoFocus
                    onChange={(e) => setRenaming({ id: c.id, name: e.target.value })}
                    onKeyDown={(e) => {
                      if (e.key === 'Enter') void rename();
                      if (e.key === 'Escape') {
                        e.stopPropagation();
                        setRenaming(null);
                      }
                    }}
                    onBlur={() => void rename()}
                  />
                ) : (
                  <span className="wl-calendar__name">{c.name}</span>
                )}
                <span className="wl-card__meta">{maskUrl(c.url)}</span>
              </div>
              <p className={c.error ? 'wl-hint wl-hint--error' : 'wl-hint'}>
                {c.error
                  ? t('Letzter Abruf fehlgeschlagen: {e}', { e: c.error })
                  : c.fetchedAt
                    ? t('Abgerufen {day}, {time} · {n} Termine', { day: formatDay(c.fetchedAt), time: formatTime(c.fetchedAt), n: c.events })
                    : t('Noch nicht abgerufen')}
              </p>
              {c.warnings.map((w) => (
                <p key={w} className="wl-hint">
                  {w}
                </p>
              ))}
              <div className="wl-card__actions">
                <button type="button" className="wl-btn wl-btn--small" onClick={() => setRenaming({ id: c.id, name: c.name })}>
                  {t('Umbenennen')}
                </button>
                {confirmRemove === c.id ? (
                  <>
                    <button type="button" className="wl-btn wl-btn--small wl-btn--danger" onClick={() => void remove(c.id)}>
                      {t('Wirklich entfernen')}
                    </button>
                    <button type="button" className="wl-btn wl-btn--small wl-btn--quiet" onClick={() => setConfirmRemove(null)}>
                      {t('Abbrechen')}
                    </button>
                  </>
                ) : (
                  <button
                    type="button"
                    className="wl-btn wl-btn--small wl-btn--quiet"
                    title={t('Abo und gespeicherte Termine entfernen; angelegte Notizen bleiben')}
                    onClick={() => setConfirmRemove(c.id)}
                  >
                    {t('Entfernen')}
                  </button>
                )}
              </div>
            </li>
          ))}
        </ul>
      )}
      {calendars && calendars.length > 0 && (
        <p>
          <button type="button" className="wl-btn wl-btn--small" disabled={busy !== null} onClick={() => void refresh()}>
            {busy === 'refresh' ? t('Wird abgerufen …') : t('Jetzt abrufen')}
          </button>
        </p>
      )}
      <form
        className="wl-calendar-add"
        onSubmit={(e) => {
          e.preventDefault();
          void add();
        }}
      >
        <label>
          {t('Name (optional)')}
          <input className="wl-input" value={name} placeholder={t('z. B. Arbeit')} onChange={(e) => setName(e.target.value)} />
        </label>
        <label>
          {t('ICS-Adresse')}
          <input
            className="wl-input"
            type="url"
            required
            autoComplete="off"
            spellCheck={false}
            placeholder="https://… .ics"
            value={url}
            onChange={(e) => setUrl(e.target.value)}
          />
        </label>
        <button type="submit" className="wl-btn" disabled={busy !== null || !url.trim()}>
          {busy === 'add' ? t('Wird abgerufen …') : t('Kalender hinzufügen')}
        </button>
      </form>
      <p className="wl-hint">
        {t('Die Adresse ist der private ICS- bzw. iCal-Link aus den Einstellungen des Kalenders (auch „webcal://“). Wer ihn kennt, kann den Kalender lesen: Weile speichert ihn unverschlüsselt in der Bibliothek, zeigt ihn nur gekürzt und nimmt ihn nicht in den Export auf.')}
      </p>
      {failure && <p className="wl-hint wl-hint--error">{failure}</p>}
    </section>
  );
}
