import { useEffect, useId, useMemo, useRef, useState } from 'react';
import type { MailConfig, MailInboxInfo, MailOtherInbox, WeileApi } from '../api/types';
import { useSettingsReload } from '../lib/settingsReload';
import { formatDay, formatTime } from '../lib/time';
import { getLang, t, tn } from '../i18n';
import { Button } from './Confirm';
import { Frame } from './DecideDialog';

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

/** „PC“, „Laptop“ und „MacBook“ */
function deviceNames(devices: MailOtherInbox[]): string {
  const quoted = devices.map(({ name }) => t('„{name}“', { name }));
  // Britisch: ohne Komma vor „and“, wie in den übrigen englischen Texten.
  return new Intl.ListFormat(getLang() === 'de' ? 'de' : 'en-GB').format(quoted);
}

/** „Soll dieses Gerät das übernehmen?“ `turnOff`: Die anderen hören auf. */
function TakeOver({ others, onAnswer, onClose }: { others: MailOtherInbox[]; onAnswer: (turnOff: boolean) => void; onClose: () => void }) {
  const [question, risk] = [useId(), useId()];
  const several = others.length > 1;
  return (
    <Frame title={t('Mail-Eingang')} describedBy={question} busy={false} onClose={onClose}>
      <p id={question}>
        {several
          ? t('{devices} holen schon Mails ab. Soll dieses Gerät das übernehmen?', { devices: deviceNames(others) })
          : t('„{device}“ holt schon Mails ab. Soll dieses Gerät das übernehmen?', { device: others[0].name })}
      </p>
      <div className="wl-mail-ask">
        <Button busy={false} className="wl-btn wl-btn--primary" onClick={() => onAnswer(true)}>
          {t('Dort ausschalten')}
        </Button>
        <div>
          <Button busy={false} className="wl-btn" aria-describedby={risk} onClick={() => onAnswer(false)}>
            {several ? t('Auf allen lassen') : t('Auf beiden lassen')}
          </Button>
          <p id={risk} className="wl-hint">
            {t('Nur für verschiedene Postfächer: Bei demselben kann eine Mail zweimal als Notiz ankommen.')}
          </p>
        </div>
        <Button busy={false} className="wl-btn" onClick={onClose}>
          {t('Abbrechen')}
        </Button>
      </div>
    </Frame>
  );
}

/** Ein anderes Gerät holt auch ab. */
function AlsoThere({ device, busy, onTurnOff }: { device: MailOtherInbox; busy: boolean; onTurnOff: () => void }) {
  const id = useId();
  return (
    <div className="wl-mail-other">
      <p id={id} className="wl-hint">
        {t('„{device}“ holt auch Mails ab.', { device: device.name })}
      </p>
      <Button busy={busy} aria-describedby={id} onClick={onTurnOff}>
        {t('Dort ausschalten')}
      </Button>
    </div>
  );
}

/**
 * Einstellungen → Mail-Eingang (F11): Weile holt Mails aus einem eigenen Postfach per IMAP ab und
 * macht aus jeder Mail eines erlaubten Absenders eine Notiz. Das Passwort liegt im Schlüsselbund
 * des Systems; das Feld bleibt leer und zeigt nur, ob eins gespeichert ist.
 *
 * Auf jedem Gerät für sich; gekoppelte Geräte wissen nur, wer abholt. Wer hier einschaltet, während es ein anderes tut,
 * wird gefragt. Umgekehrt kann ein anderes ihn hier jederzeit ausschalten: Das gilt, auch wenn gerade etwas eingegeben wird.
 * `onCover`: Die Frage liegt über der App. `onError`: für das, was erst nach dem Verlassen der Einstellungen schiefging.
 */
export function MailSettings({ api, onCover, onError }: { api: WeileApi; onCover?: (covered: boolean) => void; onError?: (message: string) => void }) {
  const [info, setInfo] = useState<MailInboxInfo | null>(null);
  /** Eingaben; für `enabled` gilt `wanted`. */
  const [draft, setDraft] = useState<MailConfig | null>(null);
  /** Der Haken, solange er vom Gespeicherten abweicht: Nur das hat der Nutzer hier selbst gewählt. Sonst folgt er ihm. */
  const [wanted, setWanted] = useState<boolean | null>(null);
  const [senders, setSenders] = useState('');
  const [password, setPassword] = useState('');
  const [busy, setBusy] = useState<'save' | 'test' | 'check' | 'remove' | 'other' | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [confirmRemove, setConfirmRemove] = useState(false);
  /** Diese Geräte holen ab; die Frage dazu ist offen. */
  const [asking, setAsking] = useState<MailOtherInbox[] | null>(null);
  /** Die Geräte, die zuletzt von hier ausgeschaltet wurden. Ob sie es schon wissen, ist nicht bekannt. */
  const [turnedOff, setTurnedOff] = useState<MailOtherInbox[]>([]);
  const later = useRef<HTMLParagraphElement>(null);

  /** Zeigt den gespeicherten Stand; Eingaben bleiben stehen. */
  const show = (i: MailInboxInfo) => {
    setInfo(i);
    setWanted((w) => (w === i.config.enabled ? null : w));
  };
  /** Auch die Eingaben. */
  const adopt = (i: MailInboxInfo) => {
    setInfo(i);
    setWanted(null);
    setDraft(i.config);
    setSenders(sendersText(i.config.allowedSenders));
    setPassword('');
  };

  // Ob andere abholen, kommt mit den geteilten Einstellungen, alles andere mit dem eigenen Ereignis.
  const changes = useMemo(
    () => ({
      onSettingsChanged: (h: () => void) => {
        const offs = [api.onSettingsChanged(h), api.onMailInboxChanged(h)];
        return () => offs.forEach((off) => off());
      },
    }),
    [api],
  );
  const write = useSettingsReload(
    changes,
    () => api.mailInboxInfo(),
    (i) => {
      if (draft) return show(i);
      setFailure(null);
      adopt(i);
    },
    (e) => {
      if (!draft) setFailure(message(e));
    },
  );

  const cover = useRef({ onCover, asking: false, alive: false });
  cover.current.onCover = onCover;
  /** Öffnet oder schließt die Frage; in einem Zug mit der Sperre, damit der Fokus danach zurückfindet. */
  const ask = (others: MailOtherInbox[] | null) => {
    const c = cover.current;
    c.asking = others !== null;
    c.onCover?.(c.asking);
    setAsking(others);
  };
  useEffect(() => {
    const c = cover.current;
    c.alive = true;
    return () => {
      c.alive = false;
      if (c.asking) c.onCover?.(false);
      c.asking = false;
    };
  }, []);

  // Der Knopf am Hinweis ist mit dem Hinweis weg: weiter bei dem, was jetzt dort steht.
  useEffect(() => {
    if (turnedOff.length && (document.activeElement === document.body || !document.activeElement)) later.current?.focus({ preventScroll: true });
  }, [turnedOff]);

  if (!info || !draft) {
    return failure ? <p className="wl-hint wl-hint--error">{failure}</p> : null;
  }

  const enabled = wanted ?? info.config.enabled;
  const current = (): MailConfig => ({ ...draft, enabled, allowedSenders: sendersList(senders) });
  const configured = info.config.host !== '' && info.config.username !== '';

  /** Zeigt einen Fehler hier an, nach dem Verlassen der Einstellungen in der App: `later` sagt dort, worum es geht. */
  const fail = (text: string, later: string) => (cover.current.alive ? setFailure(text) : onError?.(later));

  /** `later`: Fehlertext für die App, falls die Einstellungen dann schon zu sind; ohne ihn sagt sie nichts. */
  const run = async (what: NonNullable<typeof busy>, f: () => Promise<void>, later?: (e: string) => string) => {
    setFailure(null);
    setNotice(null);
    setTurnedOff([]);
    setBusy(what);
    try {
      await f();
    } catch (e) {
      if (later) fail(message(e), later(message(e)));
      else setFailure(message(e));
    } finally {
      setBusy(null);
    }
  };

  /** `wasEnabled`: Stand, von dem diese Eingaben ausgehen. */
  const store = async (enabled: boolean, wasEnabled: boolean, turnOff: MailOtherInbox[] = []) => {
    const ids = turnOff.map((o) => o.deviceId);
    const saved = await write(() => api.saveMailInbox({ ...current(), enabled }, password || null, ids, wasEnabled));
    adopt(saved);
    // Ein anderes Gerät kann ihn inzwischen ausgeschaltet haben.
    setNotice(saved.config.enabled ? t('Gespeichert. Weile ruft jetzt ab.') : t('Gespeichert.'));
    if (saved.config.enabled) setTurnedOff(turnOff);
    if (saved.oldPasswordError) {
      const left = t('Nur das alte Passwort ließ sich nicht aus dem Schlüsselbund entfernen: {e}', { e: saved.oldPasswordError });
      fail(left, `${t('Der Mail-Eingang ist gespeichert.')} ${left}`);
    }
  };
  const notSaved = (e: string) => t('Der Mail-Eingang wurde nicht gespeichert: {e}', { e });

  const save = () =>
    run('save', async () => {
      if (!enabled) return store(false, info.config.enabled);
      // Zählt, was jetzt gilt: Vielleicht holt inzwischen ein anderes Gerät ab, oder es hat ihn hier ausgeschaltet.
      const now = await api.mailInboxInfo();
      show(now);
      const on = wanted ?? now.config.enabled;
      if (!on || now.config.enabled || !now.others.length) return store(on, now.config.enabled);
      // Sind die Einstellungen schon zu, sähe niemand die Frage.
      if (!cover.current.alive) throw new Error(t('Ein anderes Gerät holt schon Mails ab.'));
      ask(now.others);
    }, notSaved);

  const answer = (others: MailOtherInbox[]) => {
    ask(null);
    void run('save', () => store(true, false, others), notSaved);
  };

  /** Schaltet nur dort aus; Eingaben hier werden dabei nicht gespeichert. */
  const turnOffThere = (device: MailOtherInbox) =>
    run('other', async () => {
      const now = await api.mailInboxInfo();
      show(now);
      const id = device.deviceId;
      // Hier inzwischen aus oder dort schon: nichts mehr zu tun.
      if (!now.config.enabled || !now.others.some((o) => o.deviceId === id)) return;
      show(await write(() => api.saveMailInbox(now.config, null, [id], true)));
      setTurnedOff([device]);
    }, (e) => t('Der Mail-Eingang auf „{device}“ wurde nicht ausgeschaltet: {e}', { device: device.name, e }));

  const test = () =>
    run('test', async () => {
      const n = await api.testMailInbox(current(), password || null);
      setNotice(tn(n, 'Verbindung klappt · {n} Mail im Posteingang', 'Verbindung klappt · {n} Mails im Posteingang'));
    });

  const check = () => run('check', async () => show(await api.checkMailInbox()));

  const remove = () =>
    run('remove', async () => {
      const removed = await write(() => api.removeMailInbox());
      adopt(removed);
      setConfirmRemove(false);
      const e = removed.oldPasswordError;
      if (e) fail(t('Entfernt, aber das Passwort ließ sich nicht aus dem Schlüsselbund löschen: {e}', { e }), t('Der Mail-Eingang ist entfernt, aber das Passwort ließ sich nicht aus dem Schlüsselbund löschen: {e}', { e }));
    }, (e) => t('Der Mail-Eingang wurde nicht entfernt: {e}', { e }));

  const { status } = info;
  // Danach steht in den Feldern, was gespeichert ist: Was währenddessen getippt würde, ginge verloren.
  const locked = busy === 'save' || busy === 'remove';
  const others = info.config.enabled ? info.others : [];
  // Holt eins davon doch (wieder) ab, stimmt der Satz nicht mehr.
  const pending = info.config.enabled && turnedOff.length > 0 && !others.some((o) => turnedOff.some((x) => x.deviceId === o.deviceId));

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
            readOnly={locked}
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
            readOnly={locked}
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
            readOnly={locked}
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
            readOnly={locked}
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
            readOnly={locked}
            rows={3}
            spellCheck={false}
            placeholder="ich@example.org"
            value={senders}
            onChange={(e) => setSenders(e.target.value)}
          />
        </label>
        <label className="wl-help__check">
          <input type="checkbox" checked={enabled} aria-disabled={locked || undefined} onChange={(e) => locked || setWanted(e.target.checked === info.config.enabled ? null : e.target.checked)} />
          {t('Mails abrufen')}
        </label>
        <div className="wl-card__actions">
          {/* Behält den Fokus: Nach der Frage geht es hier weiter. */}
          <Button type="submit" busy={busy !== null}>
            {busy === 'save' ? t('Wird gespeichert …') : t('Speichern')}
          </Button>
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
      {pending && (
        <p ref={later} className="wl-hint wl-mail-later" role="status" tabIndex={-1}>
          {/* Stehen darunter noch andere, ist sonst nicht klar, wo. */}
          {others.length > 0 && `${deviceNames(turnedOff)}: `}
          {turnedOff.length > 1 ? t('Wird dort ausgeschaltet, sobald die Geräte verbunden sind.') : t('Wird dort ausgeschaltet, sobald es verbunden ist.')}
        </p>
      )}
      {others.map((o) => (
        <AlsoThere key={o.deviceId} device={o} busy={busy !== null} onTurnOff={() => void turnOffThere(o)} />
      ))}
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
      {asking && <TakeOver others={asking} onClose={() => ask(null)} onAnswer={(turnOff) => answer(turnOff ? asking : [])} />}
    </section>
  );
}
