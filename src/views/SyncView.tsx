import { useEffect, useRef, useState } from 'react';
import type { SyncCheckReport, SyncPeerView, SyncStatus, WeileApi } from '../api/types';
import { SyncIcon } from '../components/icons';
import { useMinuteTick } from '../lib/clock';
import { CLOCK_SKEW_MS, count, errorKind, errorText, peerLine, syncLine, useSync } from '../lib/sync';
import { formatTime, MINUTE } from '../lib/time';
import { t, tn } from '../i18n';

/** So lange darf die Suche dauern, bevor die Prüfliste erscheint. */
const SEARCH_MS = 15_000;

interface Props {
  api: WeileApi;
  now?: () => number;
  /** „Mit einem Gerät verbinden …“; mit Gerät: „Wieder verbinden …“ zu einem, das dieses nicht mehr kennt. */
  onConnect?: (peer?: SyncPeerView) => void;
}

/** Abgleich mit anderen Geräten im lokalen Netz (nur Desktop): Stand, Geräte, Prüfen, Verlassen. */
export function SyncView({ api, now = Date.now, onConnect = () => {} }: Props) {
  const sync = useSync(api);
  const { status, failure, adopt, load } = sync;
  useMinuteTick();
  const heading = useRef<HTMLHeadingElement>(null);
  // Was nach „Verlassen“ oder einem neuen Schlüssel noch von Hand zu tun ist.
  const [notice, setNotice] = useState<string | null>(null);
  /** Der Knopf ist weg oder steht jetzt für etwas anderes: von oben weiterlesen. */
  const done = (text: string | null = null) => {
    setNotice(text);
    heading.current?.focus();
  };

  const pairing = !!status?.running && status.pairingUntil !== null && status.pairingUntil > now();
  const line = status?.available ? syncLine(status, now()) : null;
  const said = useAnnounced(line && (pairing ? t('Bereit zum Koppeln') : line.plain));

  const frame = (children: React.ReactNode) => (
    <main className="wl-trash wl-sync" aria-label={t('Sync')} aria-busy={status === undefined && !failure}>
      <h1 ref={heading} tabIndex={-1} className="wl-trash__title">
        {t('Sync')}
      </h1>
      {children}
    </main>
  );

  const unread = failure && (
    <p className="wl-hint wl-hint--error" role="alert">
      {t('Der Stand ließ sich nicht lesen: {e}', { e: failure })}{' '}
      <button type="button" className="wl-btn wl-btn--small" onClick={() => void load()}>
        {t('Erneut versuchen')}
      </button>
    </p>
  );
  if (!status) return frame(unread || (status === null && <p className="wl-hint">{t('Sync gibt es nur in der Desktop-App.')}</p>));
  if (!line) return frame(<p className="wl-hint">{t('Sync gibt es in dieser Version noch nicht.')}</p>);

  const common = { api, status, now, adopt, load, done };
  const newKey = <NewKey {...common} />;
  const stuck = status.problem !== null || status.removedHere;

  return frame(
    <>
      <p className="wl-notice wl-sync__test" role="note">
        <span>
          {t('Testversion: Bearbeite dieselbe Notiz nicht auf beiden Geräten gleichzeitig. Eine offene Notiz überschreibt sonst Änderungen vom anderen Gerät.')}
        </span>
      </p>
      <p className={`wl-sync__line wl-sync__line--${line.kind}`}>
        <SyncIcon kind={line.kind} />
        <strong className="wl-sync__state">{line.text}</strong>
      </p>
      <p className="wl-visually-hidden" role="status">
        {said}
      </p>
      {unread}
      {notice && (
        <p className="wl-notice wl-sync__notice" role="status">
          <span>{notice}</span>
          <button type="button" className="wl-btn wl-btn--quiet" aria-label={t('Hinweis schließen')} onClick={() => done()}>
            ×
          </button>
        </p>
      )}
      {stuck && <Trouble {...common} newKey={newKey} />}
      {!status.enabled && !status.problem && <TurnOn {...common} />}
      {status.enabled && <ThisDevice {...common} />}
      {(status.enabled || status.peers.length > 0) && <Devices {...common} pairing={pairing} onConnect={onConnect} />}
      {status.enabled && <Advanced {...common} newKey={stuck ? null : newKey} />}
      {(status.enabled || status.peers.length > 0) && <Leave {...common} />}
    </>,
  );
}

/** Der Text, sobald er sich ändert: Beim Öffnen liest das Vorleseprogramm die Ansicht ohnehin. */
function useAnnounced(text: string | null): string {
  const last = useRef(text);
  const [said, setSaid] = useState('');
  useEffect(() => {
    if (last.current !== null && text !== null && text !== last.current) setSaid(text);
    last.current = text;
  }, [text]);
  return said;
}

interface Common {
  api: WeileApi;
  status: SyncStatus;
  now: () => number;
  adopt: (status: SyncStatus | null) => void;
  load: () => Promise<void>;
  done: (text?: string | null) => void;
}

/** Führt einen Befehl aus und merkt sich seinen Fehler; `true`, wenn er gelang. */
function useAction({ status, adopt, load }: Pick<Common, 'status' | 'adopt' | 'load'>) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const run = async (f: () => Promise<SyncStatus | void>): Promise<boolean> => {
    setError(null);
    setBusy(true);
    try {
      const next = await f();
      if (next) adopt(next);
      return true;
    } catch (e) {
      setError(e);
      void load();
      return false;
    } finally {
      setBusy(false);
    }
  };
  // Steht derselbe Grund schon als Störung da, reicht das.
  const shown = error !== null && (errorKind(error) === null || errorKind(error) !== status.problem);
  const failure = shown && (
    <p className="wl-hint wl-hint--error" role="alert">
      {errorText(error)}
    </p>
  );
  return { busy: busy || status.busy, run, failure, setError };
}

/** Rohtext eines Fehlers, zugeklappt. */
function Details({ text }: { text: string }) {
  return text ? (
    <details className="wl-sync__details">
      <summary>{t('Einzelheiten')}</summary>
      <p className="wl-hint">{text}</p>
    </details>
  ) : null;
}

interface ConfirmProps {
  /** Beschriftung des Knopfs, der die Rückfrage öffnet. */
  label: string;
  /** Zugänglicher Name der Rückfrage. */
  name: string;
  question: string;
  yes: string;
  busy: boolean;
  /** `true`: gelungen, der Aufrufer setzt den Fokus. */
  onYes: () => Promise<boolean>;
}

/** Knopf mit Rückfrage an derselben Stelle. Der Fokus geht auf „Abbrechen“ und danach zurück auf den Knopf. */
function Confirm({ label, name, question, yes, busy, onYes }: ConfirmProps) {
  const [open, setOpen] = useState(false);
  const back = useRef(false);
  const opener = useRef<HTMLButtonElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (open) cancel.current?.focus();
    else if (back.current) opener.current?.focus();
    back.current = false;
  }, [open]);
  const close = (refocus: boolean) => {
    back.current = refocus;
    setOpen(false);
  };
  return open ? (
    <div
      className="wl-sync__confirm"
      role="group"
      aria-label={name}
      onKeyDown={(e) => {
        if (e.key !== 'Escape' || busy) return;
        e.stopPropagation(); // nicht zusätzlich zur Timeline zurück
        close(true);
      }}
    >
      <p className="wl-hint">{question}</p>
      <div className="wl-confirm">
        <button type="button" className="wl-btn wl-btn--small wl-btn--danger" disabled={busy} onClick={() => void onYes().then((ok) => close(!ok))}>
          {yes}
        </button>
        <button ref={cancel} type="button" className="wl-btn wl-btn--small" disabled={busy} onClick={() => close(true)}>
          {t('Abbrechen')}
        </button>
      </div>
    </div>
  ) : (
    <button ref={opener} type="button" className="wl-btn wl-btn--small" disabled={busy} onClick={() => setOpen(true)}>
      {label}
    </button>
  );
}

function TurnOn(common: Common) {
  const { api, done } = common;
  const { busy, run, failure } = useAction(common);
  return (
    <section className="wl-sync__group" aria-label={t('Sync einschalten')}>
      <p>{t('Gleicht deine Notizen mit deinen anderen Rechnern ab, direkt im eigenen Netz und verschlüsselt, ohne Server dazwischen.')}</p>
      <p className="wl-hint">
        {t('Beim ersten Mal fragt macOS nach dem Zugriff auf das lokale Netzwerk und Windows nach der Firewall. Bitte beides erlauben, sonst finden sich die Geräte nicht.')}
      </p>
      <button type="button" className="wl-btn wl-btn--primary" disabled={busy} onClick={() => void run(() => api.syncEnable()).then((ok) => ok && done())}>
        {busy ? t('Wird eingeschaltet …') : t('Sync einschalten')}
      </button>
      {failure}
    </section>
  );
}

/** Warum der Abgleich nicht läuft, und der Ausweg. */
function Trouble({ newKey, ...common }: Common & { newKey: React.ReactNode }) {
  const { api, status, done } = common;
  const { busy, run, failure } = useAction(common);
  const [failed, setFailed] = useState(false);
  const again = async () => {
    setFailed(false);
    let left: SyncStatus['problem'] = null;
    const ok = await run(async () => {
      // Nach einem gescheiterten Einschalten ist er noch aus; erneut starten täte dann nichts.
      const next = await (status.enabled ? api.syncRetry() : api.syncEnable());
      left = next.problem;
      return next;
    });
    if (ok && !left) done();
    else setFailed(true);
  };
  const retry = (
    <button type="button" className="wl-btn wl-btn--small" disabled={busy} onClick={() => void again()}>
      {busy ? t('Wird versucht …') : t('Erneut versuchen')}
    </button>
  );
  const [text, way] = ((): [string, React.ReactNode] => {
    switch (status.problem) {
      case 'keychain_unavailable':
        return [
          t('Weile kommt nicht an den Schlüsselbund dieses Rechners; dort liegt der Schlüssel, an dem die anderen Geräte dieses erkennen. Bitte den Schlüsselbund entsperren oder den Zugriff erlauben und es dann erneut versuchen.'),
          retry,
        ];
      case 'key_missing':
        return [
          t('Der Schlüssel, an dem die anderen Geräte dieses erkennen, ist nicht mehr im Schlüsselbund. Deine Notizen sind davon nicht betroffen. Mit einem neuen Schlüssel kannst du die Geräte wieder verbinden.'),
          newKey,
        ];
      case 'key_unusable':
        return [
          t('Im Schlüsselbund steht an der Stelle des Schlüssels, an dem die anderen Geräte dieses erkennen, etwas Unbrauchbares. Deine Notizen sind davon nicht betroffen. Mit einem neuen Schlüssel kannst du die Geräte wieder verbinden.'),
          newKey,
        ];
      case 'port_in_use':
        return [
          t('Ein anderes Programm oder eine zweite Weile benutzt Port {port}, oder das System sperrt ihn. Weile versucht es von selbst weiter. Hilft das nicht, wähle einen anderen Port.', { port: status.port }),
          <PortForm {...common} />,
        ];
      case 'no_device_id':
        return [
          t('Weile kann in seinem Einstellungsordner nicht lesen oder schreiben und erkennt dieses Gerät deshalb nicht wieder. Bitte die Zugriffsrechte des Ordners prüfen und Weile neu starten.'),
          null,
        ];
      case 'no_library_id':
        return [t('Diese Bibliothek ist noch nicht für Sync vorbereitet. Das geschieht beim Öffnen: Bitte Weile neu starten.'), null];
      case 'other':
        return [t('Sync konnte nicht starten. Bitte noch einmal versuchen; bleibt es dabei, hilft ein Neustart von Weile.'), retry];
      default:
        return [
          t('Ein anderes Gerät hat dieses entfernt, und das ist endgültig. Deine Notizen bleiben hier, werden aber nicht mehr abgeglichen. Zurück geht es mit einem neuen Schlüssel; danach verbindest du die Geräte neu.'),
          newKey,
        ];
    }
  })();
  return (
    <section className="wl-sync__group wl-sync__group--trouble" role="group" aria-label={t('Störung')}>
      <p>{text}</p>
      {way}
      {failure ||
        (failed && (
          <p className="wl-hint wl-hint--error" role="alert">
            {t('Es hat noch nicht geklappt.')}
          </p>
        ))}
      <Details text={status.error ?? ''} />
    </section>
  );
}

function NewKey(common: Common) {
  const { api, done } = common;
  const { busy, run, failure } = useAction(common);
  return (
    <div>
      <Confirm
        label={t('Neuen Schlüssel erzeugen …')}
        name={t('Neuen Schlüssel erzeugen')}
        question={t('Deine Notizen bleiben. Alle Geräte müssen danach neu gekoppelt werden, und auf den anderen Geräten solltest du den alten Eintrag dieses Geräts entfernen.')}
        yes={busy ? t('Wird erzeugt …') : t('Ja, neuen Schlüssel erzeugen')}
        busy={busy}
        onYes={async () => {
          const ok = await run(() => api.syncNewKey());
          if (ok) done(t('Der neue Schlüssel ist da. Verbinde die Geräte jetzt neu und entferne auf den anderen den alten Eintrag dieses Geräts.'));
          return ok;
        }}
      />
      {failure}
    </div>
  );
}

function PortForm(common: Common) {
  const { api, status, done } = common;
  const { busy, run, failure, setError } = useAction(common);
  const [port, setPort] = useState<string | null>(null); // `null`: nichts eingegeben
  const apply = () => {
    const n = Number(port);
    if (!Number.isInteger(n) || n < 1024 || n > 65535) {
      setError(t('Der Port muss eine ganze Zahl zwischen 1024 und 65535 sein.'));
      return;
    }
    void run(() => api.syncSetPort(n)).then((ok) => {
      if (!ok) return;
      setPort(null);
      if (status.problem) done();
    });
  };
  return (
    <>
      <form
        className="wl-help__check"
        onSubmit={(e) => {
          e.preventDefault();
          apply();
        }}
      >
        <label htmlFor="wl-sync-port">{t('Port')}</label>
        <input id="wl-sync-port" inputMode="numeric" className="wl-input wl-input--port" value={port ?? String(status.port)} onChange={(e) => setPort(e.target.value)} />
        <button type="submit" className="wl-btn wl-btn--small" disabled={busy || port === null || port === String(status.port)}>
          {t('Port übernehmen')}
        </button>
        <span className="wl-hint">{t('Standard {port}; nur ändern, wenn ein anderes Programm ihn belegt.', { port: status.defaultPort })}</span>
      </form>
      {failure}
    </>
  );
}

function ThisDevice(common: Common) {
  const { api, status } = common;
  const { busy, run, failure } = useAction(common);
  const [name, setName] = useState<string | null>(null); // `null`: nichts eingegeben
  const apply = () => void run(() => api.syncSetName(name!.trim())).then((ok) => ok && setName(null));
  return (
    <section className="wl-sync__group" aria-labelledby="wl-sync-own">
      <h2 id="wl-sync-own" className="wl-tasks__heading">
        {t('Dieses Gerät')}
      </h2>
      <form
        className="wl-help__check"
        onSubmit={(e) => {
          e.preventDefault();
          if (name?.trim()) apply();
        }}
      >
        <label htmlFor="wl-sync-name">{t('Name dieses Geräts')}</label>
        <input id="wl-sync-name" className="wl-input wl-sync__name" maxLength={64} spellCheck={false} value={name ?? status.name} onChange={(e) => setName(e.target.value)} />
        <button type="submit" className="wl-btn wl-btn--small" disabled={busy || !name?.trim() || name.trim() === status.name}>
          {t('Übernehmen')}
        </button>
      </form>
      <label className="wl-help__check">
        <input type="checkbox" checked={status.paused} disabled={busy} onChange={(e) => void run(() => api.syncSetPaused(e.target.checked))} />
        {t('Pausieren')}
      </label>
      <p className="wl-hint">{t('In der Pause wird nichts abgeglichen. Die Geräte bleiben gekoppelt, und danach kommt alles nach.')}</p>
      {failure}
    </section>
  );
}

function Devices({ pairing, onConnect, ...common }: Common & { pairing: boolean; onConnect: (peer?: SyncPeerView) => void }) {
  const { api, status, now } = common;
  const { busy, run, failure } = useAction(common);
  const found = status.found.filter((f) => !f.paired);
  const alone = status.running && status.peers.length === 0;
  return (
    <section className="wl-sync__group" aria-labelledby="wl-sync-devices">
      <h2 id="wl-sync-devices" className="wl-tasks__heading">
        {t('Geräte')}
      </h2>
      {status.peers.length > 0 && (
        <ul className="wl-sync__peers">
          {status.peers.map((p) => (
            <Peer key={p.deviceId} {...common} peer={p} onConnect={onConnect} />
          ))}
        </ul>
      )}
      {alone && !found.length && !status.discoveryError && <Search />}
      {alone && found.length > 0 && (
        <p>{t('Im Netz gefunden: {names}. Weiter geht es mit „Mit einem Gerät verbinden …“.', { names: found.map((f) => f.name).join(', ') })}</p>
      )}
      {status.running && status.discoveryError && (
        <>
          <p className="wl-hint">
            {t('Geräte finden sich hier nicht von selbst. Gib beim Verbinden die Adresse des anderen Geräts von Hand ein.')}
          </p>
          <Details text={status.discoveryError} />
        </>
      )}
      {pairing && <Ready until={status.pairingUntil!} name={status.name} port={status.port} now={now} />}
      {status.enabled && !status.paused && (
        <div className="wl-sync__actions">
          {status.running && (
            // Ein Knopf für beides, damit der Fokus bleibt.
            <button type="button" className="wl-btn" disabled={busy} onClick={() => void run(() => api.syncAllowPairing(!pairing))}>
              {pairing ? t('Nicht mehr annehmen') : t('Gerät hinzufügen')}
            </button>
          )}
          <button type="button" className="wl-btn" disabled={busy} onClick={() => onConnect()}>
            {t('Mit einem Gerät verbinden …')}
          </button>
        </div>
      )}
      {status.enabled && !status.paused && status.running && !pairing && (
        <p className="wl-hint">{t('Auf dem einen Gerät „Gerät hinzufügen“ drücken, auf dem anderen „Mit einem Gerät verbinden …“.')}</p>
      )}
      {failure}
      {status.openConflicts > 0 && (
        <p className="wl-hint">
          {tn(
            status.openConflicts,
            '{n} Stelle wurde auf zwei Geräten geändert. Weile zeigt eine der Fassungen, die andere steht in der Historie. Auswählen lässt sie sich in dieser Testversion noch nicht.',
            '{n} Stellen wurden auf zwei Geräten geändert. Weile zeigt je eine der Fassungen, die andere steht in der Historie. Auswählen lässt sie sich in dieser Testversion noch nicht.',
          )}
        </p>
      )}
      {status.openQuestions > 0 && (
        <p className="wl-hint">
          {tn(
            status.openQuestions,
            '{n} Löschung wartet, weil auf einem anderen Gerät noch etwas daran geändert wurde. Entscheiden lässt sie sich in dieser Testversion noch nicht.',
            '{n} Löschungen warten, weil auf einem anderen Gerät noch etwas daran geändert wurde. Entscheiden lassen sie sich in dieser Testversion noch nicht.',
          )}
        </p>
      )}
    </section>
  );
}

/** Läuft nur, solange nichts gefunden ist; danach fängt die Zeit neu an. */
function Search() {
  const [long, setLong] = useState(false);
  useEffect(() => {
    const timer = setTimeout(() => setLong(true), SEARCH_MS);
    return () => clearTimeout(timer);
  }, []);
  if (!long) return <p className="wl-hint">{t('Sucht im Netz nach anderen Geräten …')}</p>;
  return (
    <div role="group" aria-labelledby="wl-sync-nothing" className="wl-sync__checklist">
      <h3 id="wl-sync-nothing" className="wl-help__subtitle">
        {t('Kein Gerät gefunden')}
      </h3>
      <ol className="wl-hint">
        {/* Die Reihenfolge ist die Wahrscheinlichkeit. */}
        <li>{t('Sind beide Geräte im selben Netz? Ein Gast-WLAN oder ein VPN trennt sie.')}</li>
        <li>{t('Ist Weile auf dem anderen Gerät offen, Sync dort eingeschaltet und auf einem der beiden „Gerät hinzufügen“ gedrückt?')}</li>
        <li>{t('macOS: In den Systemeinstellungen unter Datenschutz & Sicherheit → Lokales Netzwerk muss Weile erlaubt sein.')}</li>
        <li>{t('Windows: Die Firewall muss Weile in privaten Netzen durchlassen.')}</li>
        <li>{t('Hilft das nicht, gib beim Verbinden die Adresse des anderen Geräts von Hand ein.')}</li>
      </ol>
    </div>
  );
}

/** Dieses Gerät nimmt gerade Kopplungen an; zählt herunter. */
function Ready({ until, name, port, now }: { until: number; name: string; port: number; now: () => number }) {
  const [, tick] = useState(0);
  useEffect(() => {
    const timer = setInterval(() => tick((n) => n + 1), 1000);
    return () => clearInterval(timer);
  }, []);
  const left = Math.max(0, Math.ceil((until - now()) / 1000));
  return left > 0 ? (
    <div className="wl-sync__ready">
      <p role="timer">
        <strong>{t('Bereit zum Koppeln, noch {time}', { time: `${Math.floor(left / 60)}:${String(left % 60).padStart(2, '0')}` })}</strong>
      </p>
      <p className="wl-hint">
        {t('Jetzt auf dem anderen Gerät „Mit einem Gerät verbinden …“ wählen und „{name}“ aussuchen. Steht es dort nicht, gib die IP-Adresse dieses Rechners ein (sie steht in den Netzwerkeinstellungen des Systems), dahinter :{port}', { name, port })}
      </p>
    </div>
  ) : null;
}

function Peer({ peer, onConnect, ...common }: Common & { peer: SyncPeerView; onConnect: (peer: SyncPeerView) => void }) {
  const { api, status, now, done } = common;
  const { busy, run, failure } = useAction(common);
  const check = useCheck(common, peer.deviceId);
  const line = peerLine(peer, status, now());
  const name = { name: peer.name };
  const skew = Math.abs(peer.clockSkewMs ?? 0);
  return (
    <li className="wl-sync__peer">
      <h3 className="wl-help__subtitle">{peer.name}</h3>
      <p className={`wl-sync__line wl-sync__line--${line.kind}`}>
        <SyncIcon kind={line.kind} />
        <span>{line.text}</span>
      </p>
      <PeerAdvice peer={peer} status={status} onConnect={() => onConnect(peer)} />
      {!peer.connected && <Details text={peer.lastError} />}
      {skew >= CLOCK_SKEW_MS && (
        <p className="wl-hint">
          {t('Die Uhren der beiden Geräte gehen {n} Minuten auseinander. Bitte auf beiden die Uhrzeit automatisch einstellen lassen, sonst kann eine ältere Änderung als die neuere gelten.', { n: Math.round(skew / MINUTE) })}
        </p>
      )}
      <div className="wl-sync__actions">
        {status.running && check.buttons(!peer.connected)}
        <Confirm
          label={t('Entfernen …')}
          name={t('{name} entfernen', name)}
          question={t('{name} entfernen? Das gilt auf allen Geräten und ist endgültig: Zurück kommt es nur mit einem neuen Schlüssel. Die Notizen bleiben überall, auch dort.', name)}
          yes={t('Ja, entfernen')}
          busy={busy}
          onYes={async () => {
            const ok = await run(() => api.syncRemovePeer(peer.deviceId));
            if (ok) done(t('{name} ist entfernt.', name));
            return ok;
          }}
        />
      </div>
      {check.result}
      {failure}
    </li>
  );
}

/** Was der Zustand bedeutet und was zu tun ist. */
function PeerAdvice({ peer, status, onConnect }: { peer: SyncPeerView; status: SyncStatus; onConnect: () => void }) {
  if (peer.connected || !status.running) return null;
  const name = { name: peer.name };
  const [text, reconnect] = ((): [string | null, boolean] => {
    // Der Text vom Kern nennt die Versionen.
    if (peer.paused || peer.problem === 'paused')
      return [peer.paused || t('Auf den beiden Geräten laufen verschiedene Versionen von Weile. Bitte Weile auf beiden aktualisieren.'), false];
    switch (peer.problem) {
      case 'unreachable':
        return [t('Es ist aus, in einem anderen Netz, oder Sync ist dort ausgeschaltet oder pausiert. Sobald es wieder da ist, geht es von selbst weiter.'), false];
      case 'refused_there':
        return [t('{name} ist nicht nur ausgeschaltet: Dieses Gerät wurde dort entfernt, oder {name} hat inzwischen neu angefangen. Von selbst kommen die beiden nicht wieder zusammen. Deine Notizen bleiben hier; damit es weitergeht, verbinde die beiden wieder.', name), true];
      case 'device_id_changed':
        return [t('Eines der beiden Geräte hat neu angefangen, etwa mit einer zurückgespielten Sicherung, und gilt für das andere als neues Gerät. Bitte die beiden neu verbinden.'), true];
      case 'behind_own_history':
        return [t('Eines der beiden Geräte öffnet eine ältere Kopie seiner Bibliothek, etwa eine von Hand zurückkopierte. Damit nichts verloren geht, ruht der Abgleich. Bitte auf dem Gerät mit der älteren Kopie den Verbund verlassen und neu beitreten; welches das ist, steht unter „Einzelheiten“.'), false];
      case 'other':
        return [t('Weile versucht es von selbst weiter. Bleibt es dabei, starte Weile auf beiden Geräten neu.'), false];
      default:
        return [null, false];
    }
  })();
  return (
    <>
      {text && <p className="wl-hint">{text}</p>}
      {reconnect && (
        <button type="button" className="wl-btn wl-btn--small" disabled={status.busy} onClick={onConnect}>
          {t('Wieder verbinden …')}
        </button>
      )}
    </>
  );
}

type Checked = { report: SyncCheckReport } | { editing: true } | null;

/** „Jetzt vollständig prüfen“ und „Alles neu abgleichen“ mit Fortschritt und Ergebnis. */
function useCheck({ api, status, adopt, load }: Common, deviceId: string) {
  const { busy, run, failure } = useAction({ status, adopt, load });
  const [doing, setDoing] = useState<'check' | 'resync' | null>(null);
  const [checked, setChecked] = useState<Checked>(null);
  const [saved, setSaved] = useState<string | null>(null);

  const start = async (what: 'check' | 'resync') => {
    setDoing(what);
    setChecked(null);
    setSaved(null);
    await run(async () => {
      try {
        setChecked({ report: await (what === 'check' ? api.syncCheck(deviceId) : api.syncResync(deviceId)) });
      } catch (e) {
        if (errorKind(e) !== 'still_editing') throw e;
        setChecked({ editing: true });
      }
    });
    setDoing(null);
  };

  const buttons = (away: boolean) => (
    <>
      <button type="button" className="wl-btn wl-btn--small" disabled={busy || away} onClick={() => void start('check')}>
        {doing === 'check' ? t('Wird geprüft …') : t('Jetzt vollständig prüfen')}
      </button>
      <button
        type="button"
        className="wl-btn wl-btn--small"
        title={t('Schickt alles noch einmal in beide Richtungen und prüft danach')}
        disabled={busy || away}
        onClick={() => void start('resync')}
      >
        {doing === 'resync' ? t('Wird abgeglichen …') : t('Alles neu abgleichen')}
      </button>
    </>
  );

  const result = (
    <>
      <div role="status">
        {doing && <p className="wl-hint">{t('Das kann bei vielen Notizen einige Minuten dauern. Weile bleibt dabei benutzbar; das Ergebnis erscheint hier.')}</p>}
        {checked && 'editing' in checked && (
          <p className="wl-hint">{t('Hier oder auf dem anderen Gerät werden gerade Notizen bearbeitet, deshalb gibt es kein sicheres Ergebnis. Bitte noch einmal prüfen, wenn beide kurz ruhen.')}</p>
        )}
        {checked && 'report' in checked && <Report report={checked.report} />}
        {saved && <p className="wl-hint">{t('Gespeichert: {path}', { path: saved })}</p>}
      </div>
      {checked && 'report' in checked && !checked.report.equal && (
        <button type="button" className="wl-btn wl-btn--small" disabled={busy} onClick={() => void run(async () => setSaved(await api.syncSaveDiagnostic(deviceId)))}>
          {t('Diagnose speichern …')}
        </button>
      )}
      {failure}
    </>
  );
  return { buttons, result };
}

function Report({ report: r }: { report: SyncCheckReport }) {
  const counted = {
    notes: tn(r.documents, '{n} Notiz', '{n} Notizen', { n: count(r.documents) }),
    people: tn(r.people, '{n} Person', '{n} Personen', { n: count(r.people) }),
    files: tn(r.attachments, '{n} Anhang', '{n} Anhänge', { n: count(r.attachments) }),
    time: formatTime(r.checkedAt),
  };
  const repaired = r.repaired > 0 && ` ${tn(r.repaired, '{n} Abweichung wurde behoben.', '{n} Abweichungen wurden behoben.', { n: count(r.repaired) })}`;
  if (r.equal)
    return (
      <p>
        {t('Alles gleich: {notes}, {people}, {files}, geprüft um {time}', counted)}
        {repaired && `.${repaired}`}
      </p>
    );
  return (
    <>
      <p>
        <strong>
          {r.differing > 0
            ? tn(r.differing, '{n} Eintrag weicht noch ab.', '{n} Einträge weichen noch ab.', { n: count(r.differing) })
            : t('Die beiden Geräte haben noch nicht denselben Stand.')}
        </strong>
        {repaired} {t('Geprüft um {time}: {notes}, {people}, {files}.', counted)}
      </p>
      <p className="wl-hint">
        {t('Versuche es mit „Alles neu abgleichen“. Hilft das nicht, speichere die Diagnose, damit sich der Fehler finden lässt. Sie enthält keine Inhalte deiner Notizen.')}
      </p>
    </>
  );
}

function Advanced({ newKey, ...common }: Common & { newKey: React.ReactNode }) {
  const { status } = common;
  return (
    <details className="wl-sync__group wl-sync__advanced">
      <summary className="wl-tasks__heading">{t('Erweitert')}</summary>
      {status.problem !== 'port_in_use' && <PortForm {...common} />}
      <p className="wl-hint">
        {status.rejectedAttempts > 0
          ? tn(
              status.rejectedAttempts,
              '{n} Verbindung eines unbekannten oder entfernten Geräts abgewiesen, seit Sync läuft. Daten hat es keine bekommen.',
              '{n} Verbindungen unbekannter oder entfernter Geräte abgewiesen, seit Sync läuft. Daten haben sie keine bekommen.',
              { n: count(status.rejectedAttempts) },
            )
          : t('Keine abgewiesenen Verbindungen, seit Sync läuft.')}
      </p>
      {newKey && (
        <>
          <p className="wl-hint">{t('Ein neuer Schlüssel ist nur nötig, wenn Weile dazu auffordert, etwa weil dieses Gerät auf einem anderen entfernt wurde.')}</p>
          {newKey}
        </>
      )}
    </details>
  );
}

function Leave(common: Common) {
  const { api, load, done } = common;
  const { busy, run, failure } = useAction(common);
  return (
    <section className="wl-sync__group" aria-labelledby="wl-sync-leave">
      <h2 id="wl-sync-leave" className="wl-tasks__heading">
        {t('Verlassen')}
      </h2>
      <p className="wl-hint">{t('Der Verbund sind alle Geräte, die sich miteinander abgleichen. Verlassen schaltet Sync auf diesem Gerät aus.')}</p>
      <Confirm
        label={t('Verbund verlassen …')}
        name={t('Verbund verlassen')}
        question={t('Deine Notizen bleiben auf diesem Gerät. Was noch nicht abgeglichen ist, bleibt nur hier. Willst du später wieder dabei sein, musst du neu beitreten.')}
        yes={busy ? t('Wird verlassen …') : t('Ja, verlassen')}
        busy={busy}
        onYes={async () => {
          let missed: string[] = [];
          const ok = await run(async () => {
            missed = await api.syncLeave();
            await load();
          });
          const names = missed.join(', ');
          if (ok)
            done(
              missed.length
                ? tn(
                    missed.length,
                    'Dieses Gerät hat den Verbund verlassen. {names} war nicht zu erreichen; bitte dieses Gerät dort von Hand entfernen.',
                    'Dieses Gerät hat den Verbund verlassen. {names} waren nicht zu erreichen; bitte dieses Gerät dort von Hand entfernen.',
                    { names },
                  )
                : t('Dieses Gerät hat den Verbund verlassen.'),
            );
          return ok;
        }}
      />
      {failure}
    </section>
  );
}

/** Einstellungen: der Stand in einer Zeile und der Weg zur Ansicht. */
export function SyncSettings({ api, now = Date.now, onOpen }: { api: WeileApi; now?: () => number; onOpen: () => void }) {
  const { status } = useSync(api);
  useMinuteTick();
  if (!status?.available) return null;
  const line = syncLine(status, now());
  return (
    <section className="wl-settings__group" aria-labelledby="wl-settings-sync">
      <h2 id="wl-settings-sync" className="wl-tasks__heading">
        {t('Sync')}
      </h2>
      <div className="wl-help__quick">
        <p className={`wl-sync__line wl-sync__line--${line.kind}`}>
          <SyncIcon kind={line.kind} />
          <span>{line.text}</span>
        </p>
        <p className="wl-hint">{t('Gleicht deine Notizen mit deinen anderen Rechnern im selben Netz ab (Testversion).')}</p>
        <button type="button" className="wl-btn wl-btn--small" onClick={onOpen}>
          {t('Sync öffnen …')}
        </button>
      </div>
    </section>
  );
}
