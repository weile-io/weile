import { useEffect, useState } from 'react';
import type { MailConfig, MailInboxInfo, WeileApi } from '../api/types';
import { formatDay, formatTime } from '../lib/time';
import { t, tn } from '../i18n';

/** Eingabefeld der erlaubten Absender: eine Adresse pro Zeile. */
function sendersText(list: string[]): string {
  return list.join('\n');
}

/** Fehler der Tauri-Commands sind Texte, die der Vorschau `Error`-Objekte. */
function message(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

function sendersList(text: string): string[] {
  return text
    .split(/[\n,;]+/)
    .map((s) => s.trim())
    .filter(Boolean);
}

/**
 * Einstellungen → Mail-Eingang (F11): Weile holt Mails aus einem eigenen Postfach per IMAP ab und
 * macht aus jeder Mail eines erlaubten Absenders eine Notiz. Das Passwort liegt im Schlüsselbund
 * des Systems; das Feld bleibt leer und zeigt nur, ob eins gespeichert ist.
 */
export function MailSettings({ api }: { api: WeileApi }) {
  const [info, setInfo] = useState<MailInboxInfo | null>(null);
  const [draft, setDraft] = useState<MailConfig | null>(null);
  const [senders, setSenders] = useState('');
  const [password, setPassword] = useState('');
  const [busy, setBusy] = useState<'save' | 'test' | 'check' | 'remove' | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [confirmRemove, setConfirmRemove] = useState(false);

  const adopt = (i: MailInboxInfo) => {
    setInfo(i);
    setDraft(i.config);
    setSenders(sendersText(i.config.allowedSenders));
    setPassword('');
  };

  useEffect(() => {
    let alive = true;
    api.mailInboxInfo().then(
      (i) => alive && adopt(i),
      (e) => alive && setFailure(message(e)),
    );
    // Nur den Status nachladen: Eingaben, die noch nicht gespeichert sind, bleiben stehen.
    const off = api.onMailInboxChanged(() => {
      void api.mailInboxInfo().then((i) => alive && setInfo(i), () => {});
    });
    return () => {
      alive = false;
      off();
    };
  }, [api]);

  if (!info || !draft) {
    return failure ? <p className="wl-hint wl-hint--error">{failure}</p> : null;
  }

  const current = (): MailConfig => ({ ...draft, allowedSenders: sendersList(senders) });
  const configured = info.config.host !== '' && info.config.username !== '';

  const run = async (what: NonNullable<typeof busy>, f: () => Promise<void>) => {
    setFailure(null);
    setNotice(null);
    setBusy(what);
    try {
      await f();
    } catch (e) {
      setFailure(message(e));
    } finally {
      setBusy(null);
    }
  };

  const save = (enabled = draft.enabled) =>
    run('save', async () => {
      adopt(await api.saveMailInbox({ ...current(), enabled }, password || null));
      setNotice(enabled ? t('Gespeichert. Weile ruft jetzt ab.') : t('Gespeichert.'));
    });

  const test = () =>
    run('test', async () => {
      const n = await api.testMailInbox(current(), password || null);
      setNotice(tn(n, 'Verbindung klappt · {n} Mail im Posteingang', 'Verbindung klappt · {n} Mails im Posteingang'));
    });

  const check = () => run('check', async () => setInfo(await api.checkMailInbox()));

  const remove = () =>
    run('remove', async () => {
      adopt(await api.removeMailInbox());
      setConfirmRemove(false);
    });

  const { status } = info;

  return (
    <section className="wl-help__quick" aria-label={t('Mail-Eingang')}>
      <p className="wl-hint">
        {t('Notizen vom Handy oder von unterwegs: Mails an ein eigenes Postfach werden Notizen. Der Betreff wird der Titel, der Text der Inhalt (mit #tags und „- [ ]“ für Aufgaben), Anhänge wie Fotos und Sprachnotizen kommen mit. Zeitpunkt ist der Versand der Mail. Abgerufen wird beim Start, alle 5 Minuten und mit „Jetzt abrufen“.')}
      </p>
      <p className="wl-hint">
        {t('Bitte ein Postfach nur für Weile nehmen: Weile arbeitet den ganzen Posteingang ab. Mails erlaubter Absender kommen danach in den Ordner „{imported}“, alle anderen nach „{rejected}“. Gelöscht wird nichts.', {
          imported: info.importedFolder,
          rejected: info.rejectedFolder,
        })}
      </p>
      <form
        className="wl-mail-form"
        onSubmit={(e) => {
          e.preventDefault();
          void save();
        }}
      >
        <label>
          {t('IMAP-Server')}
          <input
            className="wl-input"
            autoComplete="off"
            spellCheck={false}
            placeholder="imap.example.org"
            value={draft.host}
            onChange={(e) => setDraft({ ...draft, host: e.target.value })}
          />
        </label>
        <label>
          {t('IMAP-Port')}
          <input
            className="wl-input wl-mail-form__port"
            type="number"
            min={1}
            max={65535}
            value={draft.port}
            onChange={(e) => setDraft({ ...draft, port: Number(e.target.value) || 993 })}
          />
        </label>
        <label>
          {t('Benutzername')}
          <input
            className="wl-input"
            autoComplete="off"
            spellCheck={false}
            value={draft.username}
            onChange={(e) => setDraft({ ...draft, username: e.target.value })}
          />
        </label>
        <label>
          {t('Passwort')}
          <input
            className="wl-input"
            type="password"
            autoComplete="new-password"
            placeholder={info.hasPassword ? t('gespeichert – leer lassen, um es zu behalten') : ''}
            value={password}
            onChange={(e) => setPassword(e.target.value)}
          />
        </label>
        <label>
          {t('Erlaubte Absender (eine Adresse pro Zeile)')}
          <textarea
            className="wl-input"
            rows={3}
            spellCheck={false}
            placeholder="ich@example.org"
            value={senders}
            onChange={(e) => setSenders(e.target.value)}
          />
        </label>
        <label className="wl-help__check">
          <input type="checkbox" checked={draft.enabled} onChange={(e) => setDraft({ ...draft, enabled: e.target.checked })} />
          {t('Mails abrufen')}
        </label>
        <div className="wl-card__actions">
          <button type="submit" className="wl-btn wl-btn--small" disabled={busy !== null}>
            {busy === 'save' ? t('Wird gespeichert …') : t('Speichern')}
          </button>
          <button type="button" className="wl-btn wl-btn--small" disabled={busy !== null || !draft.host.trim() || !draft.username.trim()} onClick={() => void test()}>
            {busy === 'test' ? t('Wird geprüft …') : t('Verbindung testen')}
          </button>
          {info.config.enabled && (
            <button type="button" className="wl-btn wl-btn--small" disabled={busy !== null} onClick={() => void check()}>
              {busy === 'check' ? t('Wird abgerufen …') : t('Jetzt abrufen')}
            </button>
          )}
          {configured &&
            (confirmRemove ? (
              <>
                <button type="button" className="wl-btn wl-btn--small wl-btn--danger" disabled={busy !== null} onClick={() => void remove()}>
                  {t('Wirklich entfernen')}
                </button>
                <button type="button" className="wl-btn wl-btn--small wl-btn--quiet" onClick={() => setConfirmRemove(false)}>
                  {t('Abbrechen')}
                </button>
              </>
            ) : (
              <button
                type="button"
                className="wl-btn wl-btn--small wl-btn--quiet"
                title={t('Einstellungen und gespeichertes Passwort entfernen; angelegte Notizen bleiben')}
                onClick={() => setConfirmRemove(true)}
              >
                {t('Entfernen')}
              </button>
            ))}
        </div>
      </form>
      {notice && <p className="wl-hint">{notice}</p>}
      {failure && <p className="wl-hint wl-hint--error">{failure}</p>}
      {info.keyringError && <p className="wl-hint wl-hint--error">{info.keyringError}</p>}
      {info.config.enabled && status.checkedAt !== null && (
        <p className={status.error ? 'wl-hint wl-hint--error' : 'wl-hint'} role="status">
          {status.error
            ? t('Letzter Abruf fehlgeschlagen: {e}', { e: status.error })
            : tn(status.lastImported, 'Abgerufen {day}, {time} · {n} neue Notiz', 'Abgerufen {day}, {time} · {n} neue Notizen', {
                day: formatDay(status.checkedAt),
                time: formatTime(status.checkedAt),
              })}
        </p>
      )}
      {status.lastRejected.length > 0 && (
        <div className="wl-hint">
          {t('Nicht importiert:')}
          <ul className="wl-mail-rejected">
            {status.lastRejected.map((r, i) => (
              <li key={i}>
                {r.sender || t('unbekannter Absender')} – {r.reason}
              </li>
            ))}
          </ul>
        </div>
      )}
      {info.importedTotal > 0 && <p className="wl-hint">{tn(info.importedTotal, 'Bisher {n} Mail importiert', 'Bisher {n} Mails importiert')}</p>}
      <p className="wl-hint">
        {t('Nur IMAP über TLS (meist Port 993) mit Benutzername und Passwort; bei Gmail, iCloud und Outlook braucht es ein App-Passwort. Das Passwort liegt im Schlüsselbund des Systems, nicht in der Bibliothek und nicht im Backup.')}
      </p>
      <p className="wl-hint">
        {t('Absender lassen sich fälschen. Meldet der Mail-Server, dass die Prüfung des Absenders (DMARC) fehlschlug, importiert Weile die Mail nicht. Jede Notiz aus einer Mail endet mit „Per Mail von …“ und #mail – so sehen auch KI-Agenten, dass der Text von außen kommt.')}
      </p>
    </section>
  );
}
