import { useEffect, useRef, useState } from 'react';
import type { Calendar, WeileApi } from '../api/types';
import { looksLikeEmail, myEmailsOf, normalizeEmail } from '../lib/calendar';
import { registerDraft } from '../lib/pendingSaves';
import { useSettingsReload } from '../lib/settingsReload';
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
  const draft = useRef('');
  draft.current = [name, url].filter((x) => x.trim()).join('\n');
  useEffect(() => registerDraft(() => (draft.current ? { title: t('Neuer Kalender'), text: draft.current } : null)), []);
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
      <MyEmails api={api} />
    </section>
  );
}

/**
 * Eigene E-Mail-Adressen (beliebig viele, z. B. Arbeit und privat): Teilnehmer mit diesen Adressen
 * werden bei Terminen nicht zum Erwähnen oder Anlegen vorgeschlagen und nicht mitgezählt.
 */
function MyEmails({ api }: { api: WeileApi }) {
  const [emails, setEmails] = useState<string[] | null>(null);
  const [draft, setDraft] = useState('');
  const [failure, setFailure] = useState<string | null>(null);

  const saveSettings = useSettingsReload(
    api,
    () => api.sharedSettings().then(myEmailsOf),
    setEmails,
    () => setEmails((all) => all ?? []),
  );

  /** Jede Adresse einzeln: Was inzwischen vom anderen Gerät kam, bleibt. Scheitert eine, sind die davor gespeichert. */
  const save = async (addresses: string[], mine: boolean) => {
    setFailure(null);
    try {
      await saveSettings(async () => {
        for (const a of addresses) {
          await api.setMyEmail(a, mine);
          setEmails((all) => {
            const others = (all ?? []).filter((x) => x !== a);
            return mine ? [...others, a].sort() : others;
          });
        }
      });
      return true;
    } catch (e) {
      setFailure(t('Einstellung nicht gespeichert: {e}', { e: String(e) }));
      return false;
    }
  };

  const add = async () => {
    // Mehrere auf einmal: durch Komma, Semikolon oder Leerzeichen getrennt.
    const parts = draft.split(/[\s,;]+/).map(normalizeEmail).filter(Boolean);
    const bad = parts.filter((p) => !looksLikeEmail(p));
    if (bad.length) {
      setFailure(t('Keine E-Mail-Adresse: {text}', { text: bad.join(', ') }));
      return;
    }
    if (!parts.length || !emails) return;
    if (await save(parts, true)) setDraft('');
  };

  return (
    <div className="wl-my-emails">
      <h4 className="wl-help__subtitle">{t('Meine E-Mail-Adressen')}</h4>
      <p className="wl-hint">{t('Bei Terminen wirst du mit diesen Adressen nicht als Teilnehmer vorgeschlagen. Trage alle ein, unter denen du eingeladen wirst (z. B. Arbeit und privat).')}</p>
      {emails && emails.length > 0 && (
        <ul className="wl-my-emails__list">
          {emails.map((m) => (
            <li key={m} className="wl-my-emails__item">
              <span>{m}</span>
              <button
                type="button"
                className="wl-btn wl-btn--small wl-btn--quiet"
                aria-label={t('{email} entfernen', { email: m })}
                onClick={() => void save([m], false)}
              >
                ×
              </button>
            </li>
          ))}
        </ul>
      )}
      <form
        className="wl-calendar-add"
        onSubmit={(e) => {
          e.preventDefault();
          void add();
        }}
      >
        <label>
          {t('E-Mail-Adresse')}
          <input
            className="wl-input"
            type="text"
            inputMode="email"
            autoComplete="email"
            spellCheck={false}
            placeholder={t('z. B. vorname@firma.de')}
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
          />
        </label>
        <button type="submit" className="wl-btn" disabled={!draft.trim() || emails === null}>
          {t('Hinzufügen')}
        </button>
      </form>
      {failure && <p className="wl-hint wl-hint--error">{failure}</p>}
    </div>
  );
}
