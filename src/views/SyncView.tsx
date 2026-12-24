import { useCallback, useEffect, useRef, useState } from 'react';
import type { ConflictView, SyncCheckReport, SyncConflict, SyncFound, SyncPeerView, SyncStatus, WeileApi } from '../api/types';
import { SyncIcon } from '../components/icons';
import { useMinuteTick } from '../lib/clock';
import { conflictLine } from '../lib/conflicts';
import { keyLabel } from '../lib/keys';
import { CLOCK_SKEW_MS, count, errorKind, errorText, peerLine, syncLine, useSync, type Check, type CheckKind } from '../lib/sync';
import { daysBetween, formatDay, formatTime, MINUTE } from '../lib/time';
import { t, tj, tn } from '../i18n';

/** So lange darf die Suche dauern, bevor die Prüfliste erscheint. */
const SEARCH_MS = 15_000;
/** So oft liest die Ansicht die eigene Adresse neu, solange sie dasteht. */
const ADDRESS_MS = 10_000;

interface Props {
  api: WeileApi;
  now?: () => number;
  /** „Mit einem Gerät verbinden …“; mit Gerät: „Wieder verbinden …“ zu einem, das dieses nicht mehr kennt. */
  onConnect?: (peer?: SyncPeerView) => void;
  /** Öffnet die Notiz oder Person an der Stelle, an der etwas zu entscheiden ist. */
  onOpenConflict?: (conflict: SyncConflict) => void;
}

/** Abgleich mit anderen Geräten im lokalen Netz (nur Desktop): Stand, Geräte, Prüfen, Verlassen. */
export function SyncView({ api, now = Date.now, onConnect = () => {}, onOpenConflict = () => {} }: Props) {
  const { status, failure, checks, adopt, load, check } = useSync(api);
  useMinuteTick();
  const heading = useRef<HTMLHeadingElement>(null);
  // Was nach „Verlassen“ oder einem neuen Schlüssel noch von Hand zu tun ist.
  const [notice, setNotice] = useState<string | null>(null);
  // Beginnt eine neue Verbindung, ist er überholt.
  const connecting = !!(status?.pairing || status?.joining);
  useEffect(() => {
    if (connecting) setNotice(null);
  }, [connecting]);
  /** Inhalt des einen Bereichs, den Vorleseprogramme beobachten. */
  const [said, setSaid] = useState({ text: '', n: 0 });
  const say = useCallback((text: string) => setSaid(({ n }) => ({ text, n: n + 1 })), []);
  // Wo die Rückfrage zum neuen Schlüssel offen ist: Sie bleibt dort, auch wenn sich der Zustand ändert.
  const [asking, setAsking] = useState<'trouble' | 'advanced' | null>(null);
  /** Der Knopf ist weg oder steht jetzt für etwas anderes: von oben weiterlesen. */
  const done = (text: string | null = null) => {
    setNotice(text);
    if (text) say(text);
    heading.current?.focus();
  };

  const pairing = !!status?.running && status.pairingUntil !== null && status.pairingUntil > now();
  const [, tick] = useState(0);
  useEffect(() => {
    if (!pairing) return;
    const second = setInterval(() => tick((n) => n + 1), 1000);
    // Einen Netzwechsel meldet niemand; angezeigt wird hier die eigene Adresse.
    const address = setInterval(() => void load(), ADDRESS_MS);
    return () => {
      clearInterval(second);
      clearInterval(address);
    };
  }, [pairing, load]);

  const line = status?.available ? syncLine(status, now()) : null;
  const plain = line && (pairing ? t('Bereit zum Koppeln') : line.plain);
  // Erst bei einer Änderung: Beim Öffnen liest das Vorleseprogramm die Ansicht ohnehin.
  const last = useRef(plain);
  useEffect(() => {
    if (last.current !== null && plain !== null && plain !== last.current) say(plain);
    last.current = plain;
  }, [plain, say]);

  const frame = (children: React.ReactNode) => (
    <main className="wl-trash wl-sync" aria-label={t('Sync')} aria-busy={status === undefined && !failure}>
      <h1 ref={heading} tabIndex={-1} className="wl-trash__title">
        {t('Sync')}
      </h1>
      {children}
      <div className="wl-visually-hidden" role="status">
        {/* Ein neues Element, damit auch derselbe Text noch einmal vorgelesen wird. */}
        <span key={said.n}>{said.text}</span>
      </div>
    </main>
  );

  const unread = failure && (
    <p className="wl-hint wl-hint--error" role="alert">
      {t('Weile konnte nicht feststellen, wie es um den Sync steht: {e}', { e: failure })}{' '}
      <button type="button" className="wl-btn wl-btn--small" onClick={() => void load()}>
        {t('Erneut versuchen')}
      </button>
    </p>
  );
  if (!status) return frame(unread || (status === null && <p className="wl-hint">{t('Sync gibt es nur in der Desktop-App.')}</p>));
  if (!line) return frame(<p className="wl-hint">{t('Sync gibt es in dieser Version noch nicht.')}</p>);

  const common = { api, status, now, adopt, load, done, say };
  const stuck = status.problem !== null || status.removedHere;
  const keyHelps = status.removedHere || status.problem === 'key_missing' || status.problem === 'key_unusable';
  const known = status.enabled || status.peers.length > 0;
  const newKey = (where: 'trouble' | 'advanced', offered: boolean) =>
    (asking === where || (asking === null && offered)) && <NewKey {...common} onAsk={(open) => setAsking(open ? where : null)} />;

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
      {status.openConflicts > 0 && <Conflicts api={api} status={status} onOpen={onOpenConflict} />}
      {status.openQuestions > 0 && <Open questions={status.openQuestions} />}
      {unread}
      {notice && (
        <p className="wl-notice">
          <span>{notice}</span>
          <button type="button" className="wl-btn wl-btn--quiet" aria-label={t('Hinweis schließen')} onClick={() => done()}>
            ×
          </button>
        </p>
      )}
      {(stuck || asking === 'trouble') && <Trouble {...common} newKey={newKey('trouble', keyHelps)} />}
      {!status.enabled && !status.problem && <TurnOn {...common} />}
      {known && <Devices {...common} pairing={pairing} onConnect={onConnect} checks={checks} check={check} />}
      {status.enabled && <ThisDevice {...common} />}
      {(status.enabled || asking === 'advanced') && <Advanced {...common} newKey={newKey('advanced', !stuck)} />}
      {known && <Leave {...common} />}
    </>,
  );
}

/** Was zwischen zwei Fassungen zu entscheiden ist; gewählt wird in der Notiz oder bei der Person selbst. */
function Conflicts({ api, status, onOpen }: { api: WeileApi; status: SyncStatus; onOpen: (conflict: SyncConflict) => void }) {
  const [views, setViews] = useState<ConflictView[] | null>(null);
  const [failure, setFailure] = useState<unknown>(null);
  const [again, setAgain] = useState(0);
  // Mit jedem neuen Zustand: Auch bei gleicher Zahl kann es um etwas anderes gehen.
  useEffect(() => {
    let alive = true;
    api.syncConflicts().then(
      (v) => alive && (setViews(v), setFailure(null)),
      (e) => alive && setFailure(e),
    );
    return () => {
      alive = false;
    };
  }, [api, status, again]);
  if (views?.length === 0) return null;
  // Was zu derselben Notiz oder Person gehört, steht schon beieinander.
  const groups = new Map<string, ConflictView[]>();
  for (const v of views ?? []) groups.set(v.conflict.objectId, [...(groups.get(v.conflict.objectId) ?? []), v]);
  return (
    <section className="wl-sync__group" aria-label={t('Zu entscheiden')}>
      <h2 className="wl-tasks__heading">{t('Zu entscheiden')}</h2>
      <p className="wl-hint">{t('Hier wurde dieselbe Stelle auf zwei Geräten geändert. Öffne sie und wähle, was gelten soll.')}</p>
      {failure !== null && (
        <p className="wl-hint wl-hint--error" role="alert">
          {t('Die Fassungen konnten nicht geladen werden: {e}', { e: errorText(failure) })}{' '}
          <button type="button" className="wl-btn wl-btn--small" onClick={() => setAgain((n) => n + 1)}>
            {t('Erneut versuchen')}
          </button>
        </p>
      )}
      {!views && failure === null && <p className="wl-hint">{t('Lädt …')}</p>}
      {[...groups].map(([id, places]) => {
        const title = places[0].title.trim() || t('Ohne Titel');
        return (
          <div key={id} className="wl-sync__conflicts">
            <h3>{title}</h3>
            <ul aria-label={title}>
              {places.map((v) => (
                <li key={`${v.conflict.objectKind}-${v.conflict.target}`}>
                  <button type="button" className="wl-connect__device" onClick={() => onOpen(v.conflict)}>
                    {conflictLine(v)}
                  </button>
                </li>
              ))}
            </ul>
          </div>
        );
      })}
    </section>
  );
}

/** Löschfragen; entscheiden lassen sie sich noch nicht. */
function Open({ questions }: { questions: number }) {
  return (
    <div className="wl-notice wl-sync__open">
      <p>
        {tn(
          questions,
          'Eine Notiz wurde auf einem Gerät endgültig gelöscht und auf dem anderen weiter bearbeitet. Sie bleibt, wo es sie noch gibt; entscheiden kannst du das in einer späteren Version.',
          '{n} Notizen wurden auf einem Gerät endgültig gelöscht und auf dem anderen weiter bearbeitet. Sie bleiben, wo es sie noch gibt; entscheiden kannst du das in einer späteren Version.',
        )}
      </p>
    </div>
  );
}

interface Common {
  api: WeileApi;
  status: SyncStatus;
  now: () => number;
  adopt: (status: SyncStatus | null) => void;
  load: () => Promise<void>;
  done: (text?: string | null) => void;
  /** Lässt es vorlesen. */
  say: (text: string) => void;
}

/**
 * Knopf, der während `busy` nichts tut, aber den Fokus behält: Einen mit `disabled` verlöre die
 * Tastatur, und nach dem Ende stünde sie am Anfang der Seite.
 */
function Button({ busy, onClick, className = 'wl-btn wl-btn--small', ...rest }: { busy: boolean; onClick?: () => void } & React.ComponentProps<'button'>) {
  return (
    <button
      type="button"
      {...rest}
      className={className}
      aria-disabled={busy || undefined}
      onClick={(e) => {
        if (busy) e.preventDefault(); // auch kein Absenden des Formulars
        else onClick?.();
      }}
    />
  );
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
  // `mine`: der Befehl von hier läuft; `busy` ist auch wahr, solange anderswo etwas läuft.
  return { busy: busy || status.busy, mine: busy, run, failure, setError };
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
  /** Die Rückfrage geht auf oder zu. */
  onAsk?: (open: boolean) => void;
}

/** Knopf mit Rückfrage an derselben Stelle. Der Fokus geht auf „Abbrechen“ und danach zurück auf den Knopf. */
function Confirm({ label, name, question, yes, busy, onYes, onAsk }: ConfirmProps) {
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
    onAsk?.(false);
  };
  return open ? (
    <div
      className="wl-sync__confirm"
      role="group"
      aria-label={name}
      onKeyDown={(e) => {
        if (e.key !== 'Escape') return;
        e.stopPropagation(); // nicht zusätzlich zur Timeline zurück
        if (!busy) close(true);
      }}
    >
      <p className="wl-hint">{question}</p>
      <div className="wl-confirm">
        <Button className="wl-btn wl-btn--small wl-btn--danger" busy={busy} onClick={() => void onYes().then((ok) => close(!ok))}>
          {yes}
        </Button>
        <Button ref={cancel} busy={busy} onClick={() => close(true)}>
          {t('Abbrechen')}
        </Button>
      </div>
    </div>
  ) : (
    <Button
      ref={opener}
      busy={busy}
      onClick={() => {
        setOpen(true);
        onAsk?.(true);
      }}
    >
      {label}
    </Button>
  );
}

function TurnOn(common: Common) {
  const { api, done } = common;
  const { busy, mine, run, failure } = useAction(common);
  return (
    <section className="wl-sync__group" aria-label={t('Sync einschalten')}>
      <p>{t('Gleicht deine Notizen mit deinen anderen Rechnern ab, direkt im eigenen Netz und verschlüsselt, ohne Server dazwischen.')}</p>
      <p className="wl-hint">
        {t('Beim ersten Mal fragt macOS nach dem Zugriff auf das lokale Netzwerk und Windows nach der Firewall. Bitte beides erlauben, sonst finden sich die Geräte nicht.')}
      </p>
      <Button className="wl-btn wl-btn--primary" busy={busy} onClick={() => void run(() => api.syncEnable()).then((ok) => ok && done())}>
        {mine ? t('Wird eingeschaltet …') : t('Sync einschalten')}
      </Button>
      {failure}
    </section>
  );
}

/** Warum der Abgleich nicht läuft, und der Ausweg. */
function Trouble({ newKey, ...common }: Common & { newKey: React.ReactNode }) {
  const { api, status, done } = common;
  const { busy, mine, run, failure } = useAction(common);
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
    <Button busy={busy} onClick={() => void again()}>
      {mine ? t('Wird versucht …') : t('Erneut versuchen')}
    </Button>
  );
  // „Neu starten“ allein führte in die Irre: Das Fenster zu schließen lässt Weile weiterlaufen.
  const quit = { key: keyLabel('Mod+Q') };
  const [text, way] = ((): [string | null, React.ReactNode] => {
    switch (status.problem) {
      case 'keychain_unavailable':
        return [
          t('Weile kommt nicht an den Schlüsselbund dieses Rechners; dort liegt der Schlüssel, an dem die anderen Geräte dieses erkennen. Bitte den Schlüsselbund entsperren oder den Zugriff erlauben und es dann erneut versuchen.'),
          retry,
        ];
      case 'key_missing':
        return [
          t('Der Schlüssel, an dem die anderen Geräte dieses erkennen, ist nicht mehr im Schlüsselbund. Deine Notizen sind davon nicht betroffen. Mit einem neuen Schlüssel kannst du die Geräte wieder verbinden.'),
          null,
        ];
      case 'key_unusable':
        return [
          t('Im Schlüsselbund steht an der Stelle des Schlüssels, an dem die anderen Geräte dieses erkennen, etwas Unbrauchbares. Deine Notizen sind davon nicht betroffen. Mit einem neuen Schlüssel kannst du die Geräte wieder verbinden.'),
          null,
        ];
      case 'port_in_use':
        return [
          t('Ein anderes Programm oder eine zweite Weile benutzt Port {port}, oder das System sperrt ihn. Weile versucht es von selbst weiter. Hilft das nicht, wähle einen anderen Port.', { port: status.port }),
          <PortForm {...common} />,
        ];
      case 'no_device_id':
        return [
          t('Weile kann in seinem Einstellungsordner nicht lesen oder schreiben und erkennt dieses Gerät deshalb nicht wieder. Bitte die Zugriffsrechte des Ordners prüfen, dann Weile ganz beenden ({key}) und wieder öffnen.', quit),
          null,
        ];
      case 'no_library_id':
        return [t('Diese Bibliothek ist noch nicht für Sync vorbereitet. Das geschieht beim Öffnen: Bitte Weile ganz beenden ({key}) und wieder öffnen.', quit), null];
      case 'other':
        return [t('Sync konnte nicht starten. Bitte noch einmal versuchen; bleibt es dabei, Weile ganz beenden ({key}) und wieder öffnen.', quit), retry];
      default:
        if (!status.removedHere) return [null, null];
        return [
          t('Ein anderes Gerät hat dieses entfernt, und das ist endgültig. Deine Notizen bleiben hier, werden aber nicht mehr abgeglichen. Zurück geht es mit einem neuen Schlüssel; danach verbindest du die Geräte neu.'),
          null,
        ];
    }
  })();
  return (
    <section className="wl-sync__group wl-sync__group--trouble" role="group" aria-label={t('Störung')}>
      {text && <p>{text}</p>}
      {way}
      {newKey}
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

function NewKey({ onAsk, ...common }: Common & { onAsk: (open: boolean) => void }) {
  const { api, done } = common;
  const { busy, mine, run, failure } = useAction(common);
  return (
    <div>
      <Confirm
        label={t('Neuen Schlüssel erzeugen …')}
        name={t('Neuen Schlüssel erzeugen')}
        question={t('Deine Notizen bleiben. Alle Geräte müssen danach neu gekoppelt werden („Wieder verbinden“, ersetzt wird dabei nichts), und auf den anderen Geräten solltest du den alten Eintrag dieses Geräts entfernen.')}
        yes={mine ? t('Wird erzeugt …') : t('Ja, neuen Schlüssel erzeugen')}
        busy={busy}
        onAsk={onAsk}
        onYes={async () => {
          const ok = await run(() => api.syncNewKey());
          if (ok) done(t('Der neue Schlüssel ist da. Verbinde die Geräte jetzt mit „Wieder verbinden“ (ersetzt wird dabei nichts) und entferne auf den anderen den alten Eintrag dieses Geräts.'));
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
        <Button type="submit" busy={busy || port === null || port === String(status.port)}>
          {t('Port übernehmen')}
        </Button>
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
  const changed = !busy && !!name?.trim() && name.trim() !== status.name;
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
          if (changed) apply();
        }}
      >
        <label htmlFor="wl-sync-name">{t('Name dieses Geräts')}</label>
        <input id="wl-sync-name" className="wl-input wl-sync__name" maxLength={64} spellCheck={false} value={name ?? status.name} onChange={(e) => setName(e.target.value)} />
        <Button type="submit" busy={!changed}>
          {t('Übernehmen')}
        </Button>
      </form>
      <label className="wl-help__check">
        <input type="checkbox" checked={status.paused} aria-disabled={busy || undefined} onChange={(e) => !busy && void run(() => api.syncSetPaused(e.target.checked))} />
        {t('Pausieren')}
      </label>
      <p className="wl-hint">{t('In der Pause wird nichts abgeglichen. Die Geräte bleiben gekoppelt, und danach kommt alles nach.')}</p>
      {failure}
    </section>
  );
}

interface DevicesProps extends Common {
  pairing: boolean;
  onConnect: (peer?: SyncPeerView) => void;
  checks: Readonly<Record<string, Check>>;
  check: (deviceId: string, what: CheckKind) => Promise<void>;
}

function Devices({ pairing, onConnect, checks, check, ...common }: DevicesProps) {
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
            <Peer key={p.deviceId} {...common} peer={p} own={checks[p.deviceId]} check={(what) => void check(p.deviceId, what)} onConnect={onConnect} />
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
      {/* Nur solange der Knopf so heißt. */}
      {status.running &&
        !pairing &&
        (status.peers.length > 0 ? (
          <details className="wl-sync__details">
            <summary>{t('Weiteres Gerät')}</summary>
            <p>{which(found)}</p>
          </details>
        ) : (
          <p>{which(found)}</p>
        ))}
      {pairing && <Ready status={status} now={now} />}
      {status.enabled && !status.paused && (
        <div className="wl-sync__actions">
          {status.running && (
            // Ein Knopf für beides, damit der Fokus bleibt.
            <Button className="wl-btn" busy={busy} onClick={() => void run(() => api.syncAllowPairing(!pairing))}>
              {pairing ? t('Nicht mehr annehmen') : t('Gerät hinzufügen')}
            </Button>
          )}
          <Button className="wl-btn" busy={busy} onClick={() => onConnect()}>
            {t('Mit einem Gerät verbinden …')}
          </Button>
        </div>
      )}
      {failure}
    </section>
  );
}

/** Haben alle gefundenen Geräte dieselbe Bibliothek, etwa nach dem Verlassen, wird nichts ersetzt. */
const which = (found: SyncFound[]) =>
  found.length > 0 && found.every((f) => f.sameLibrary)
    ? t('{names}: dieselbe Bibliothek. Drücke „Gerät hinzufügen“ auf einem der Geräte und „Mit einem Gerät verbinden …“ auf dem anderen, dort „Wieder verbinden“. Beide Stände werden zusammengeführt, ersetzt wird nichts.', { names: found.map((f) => f.name).join(', ') })
    : t('Drücke „Gerät hinzufügen“ auf dem Gerät, dessen Notizen bleiben sollen, und „Mit einem Gerät verbinden …“ auf dem anderen. Dessen Notizen werden beim ersten Verbinden ersetzt; vorher legt Weile eine Sicherung an.');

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
        <li>{t('Ist Weile auf dem anderen Gerät offen und Sync dort eingeschaltet? „Gerät hinzufügen“ muss auf dem Gerät gedrückt sein, dessen Notizen bleiben sollen.')}</li>
        <li>{t('macOS: In den Systemeinstellungen unter Datenschutz & Sicherheit → Lokales Netzwerk muss Weile erlaubt sein.')}</li>
        <li>{t('Windows: Die Firewall muss Weile in privaten Netzen durchlassen.')}</li>
        <li>{t('Hilft das nicht, gib beim Verbinden die Adresse des anderen Geräts von Hand ein.')}</li>
      </ol>
    </div>
  );
}

/** Dieses Gerät nimmt gerade Kopplungen an. Neu gezeichnet wird es jede Sekunde von der Ansicht. */
function Ready({ status, now }: { status: SyncStatus; now: () => number }) {
  const { name, port } = status;
  const left = Math.max(0, Math.ceil((status.pairingUntil! - now()) / 1000));
  // Ohne Port nimmt das andere Gerät die Vorgabe.
  const [address, ...others] = status.addresses.map((a) => (port === status.defaultPort ? a : `${a}:${port}`));
  const typed = <strong className="wl-sync__address">{address}</strong>;
  return (
    <div className="wl-sync__ready">
      <p role="timer">
        <strong>{t('Bereit zum Koppeln, noch {time}', { time: `${Math.floor(left / 60)}:${String(left % 60).padStart(2, '0')}` })}</strong>
      </p>
      <p>
        {!address
          ? t('Jetzt auf dem anderen Gerät „Mit einem Gerät verbinden …“ wählen und „{name}“ aussuchen. Steht es dort nicht, gib dort die IP-Adresse dieses Rechners ein (sie steht in den Netzwerkeinstellungen des Systems), dahinter :{port}', { name, port })
          : others.length
            ? tj('Jetzt auf dem anderen Gerät „Mit einem Gerät verbinden …“ wählen und „{name}“ aussuchen. Steht es dort nicht, gib dort die Adresse {address} ein (oder {others}).', { name, address: typed, others: others.join(', ') })
            : tj('Jetzt auf dem anderen Gerät „Mit einem Gerät verbinden …“ wählen und „{name}“ aussuchen. Steht es dort nicht, gib dort die Adresse {address} ein.', { name, address: typed })}
      </p>
    </div>
  );
}

interface PeerProps extends Common {
  peer: SyncPeerView;
  own: Check | undefined;
  check: (what: CheckKind) => void;
  onConnect: (peer: SyncPeerView) => void;
}

function Peer({ peer, own, check: start, onConnect, ...common }: PeerProps) {
  const { api, status, now, done } = common;
  const { busy, run, failure } = useAction(common);
  const check = useCheck(common, peer, own, start);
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
      {(!peer.connected || peer.problem) && <Details text={peer.lastError} />}
      {skew >= CLOCK_SKEW_MS && (
        <p className="wl-hint">
          {t('Die Uhren der beiden Geräte gehen {n} Minuten auseinander. Bitte auf beiden die Uhrzeit automatisch einstellen lassen, sonst kann eine ältere Änderung als die neuere gelten.', { n: Math.round(skew / MINUTE) })}
        </p>
      )}
      <div className="wl-sync__actions">
        {status.running && check.buttons}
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
  if (!status.running) return null;
  const name = { name: peer.name };
  const quit = { key: keyLabel('Mod+Q') };
  const [text, reconnect] = ((): [string | null, boolean] => {
    if (peer.connected)
      return peer.problem === 'other'
        ? [t('Ein Teil kam nicht an, etwa ein beschädigter Anhang oder ein sehr großer Eintrag. Alles andere wird weiter abgeglichen. Versuche es mit „Alles neu abgleichen“; was nicht ankam, steht unter „Einzelheiten“.'), false]
        : [null, false];
    switch (peer.problem) {
      case 'unreachable':
        return [t('Es ist aus, in einem anderen Netz, oder Sync ist dort ausgeschaltet oder pausiert. Sobald es wieder da ist, geht es von selbst weiter. Hat es inzwischen einen neuen Schlüssel, verbinde die beiden neu.'), false];
      case 'refused_there':
        return [t('{name} ist nicht nur ausgeschaltet: Dieses Gerät wurde dort entfernt, oder {name} hat inzwischen neu angefangen. Von selbst kommen die beiden nicht wieder zusammen. Deine Notizen bleiben hier; damit es weitergeht, verbinde die beiden wieder.', name), true];
      case 'device_id_changed':
        return [t('Eines der beiden Geräte hat neu angefangen, etwa mit einer zurückgespielten Sicherung, und gilt für das andere als neues Gerät. Bitte die beiden neu verbinden.'), true];
      // Die Texte vom Kern nennen die Versionen bzw. das Gerät, das neu beitreten muss.
      case 'paused':
        return [peer.paused ?? t('Auf den beiden Geräten laufen verschiedene Versionen von Weile. Bitte Weile auf beiden aktualisieren.'), false];
      case 'behind_own_history':
        return [peer.paused ?? t('Eines der beiden Geräte öffnet eine ältere Kopie seiner Bibliothek. Damit nichts verloren geht, ruht der Abgleich. Bitte auf dem Gerät mit der älteren Kopie der Bibliothek neu beitreten.'), false];
      case 'other':
        return [t('Weile versucht es von selbst weiter. Bleibt es dabei, Weile auf beiden Geräten ganz beenden ({key}) und wieder öffnen.', quit), false];
      case null:
        return [peer.paused, false];
    }
  })();
  return (
    <>
      {text && <p className="wl-hint">{text}</p>}
      {!peer.connected && peer.problem === 'unreachable' && peer.paused && <p className="wl-hint">{t('Beim letzten Mal: {text}', { text: peer.paused })}</p>}
      {reconnect && (
        <Button busy={status.busy} onClick={onConnect}>
          {t('Wieder verbinden …')}
        </Button>
      )}
    </>
  );
}

/** „Jetzt vollständig prüfen“ und „Alles neu abgleichen“ mit Fortschritt und Ergebnis. */
function useCheck({ api, status, now, say, adopt, load }: Common, peer: SyncPeerView, own: Check | undefined, check: (what: CheckKind) => void) {
  const { busy, run, failure } = useAction({ status, adopt, load });
  const [saved, setSaved] = useState<{ path: string; of: number } | null>(null);
  const report = peer.lastCheck;
  const doing = own?.doing ?? (peer.checking ? 'check' : null);
  const error = own && !own.doing && own.before === (report?.number ?? null) ? own.error : null;
  const editing = errorKind(error) === 'still_editing';

  const spoken = doing ? null : editing ? editingText() : !error && report ? outcome(report) : null;
  const was = useRef(doing);
  useEffect(() => {
    if (was.current && !doing && spoken) say(spoken);
    was.current = doing;
  }, [doing, spoken, say]);

  const start = (what: CheckKind) => {
    setSaved(null);
    check(what);
  };
  const blocked = busy || doing !== null || !peer.connected;
  const buttons = (
    <>
      <Button busy={blocked} onClick={() => start('check')}>
        {doing === 'check' ? t('Wird geprüft …') : t('Jetzt vollständig prüfen')}
      </Button>
      <Button busy={blocked} title={t('Schickt alles noch einmal in beide Richtungen und prüft danach')} onClick={() => start('resync')}>
        {doing === 'resync' ? t('Wird abgeglichen …') : t('Alles neu abgleichen')}
      </Button>
    </>
  );

  const result = doing ? (
    <p className="wl-hint">{t('Das kann bei vielen Notizen einige Minuten dauern. Weile bleibt dabei benutzbar; das Ergebnis erscheint hier.')}</p>
  ) : (
    <>
      {editing && <p className="wl-hint">{editingText()}</p>}
      {error !== null && !editing && (
        <p className="wl-hint wl-hint--error" role="alert">
          {errorText(error)}
        </p>
      )}
      {error === null && report && <Report report={report} now={now()} />}
      {report && !report.equal && report.differing > 0 && (
        <Button busy={busy} onClick={() => void run(async () => setSaved({ path: await api.syncSaveDiagnostic(peer.deviceId), of: report.number }))}>
          {t('Diagnose speichern …')}
        </Button>
      )}
      {saved && saved.of === report?.number && <p className="wl-hint">{t('Gespeichert: {path}', { path: saved.path })}</p>}
      {failure}
    </>
  );
  return { buttons, result };
}

const editingText = () => t('Hier oder auf dem anderen Gerät werden gerade Notizen bearbeitet, deshalb gibt es kein sicheres Ergebnis. Bitte noch einmal prüfen, wenn beide kurz ruhen.');

/** Das Ergebnis in einem Satz. */
function outcome(r: SyncCheckReport): string {
  if (r.equal) return t('Alles gleich');
  return r.differing > 0
    ? tn(r.differing, '{n} Eintrag weicht noch ab.', '{n} Einträge weichen noch ab.', { n: count(r.differing) })
    : t('Eine kurze Prüfung hat einen Unterschied gefunden.');
}

function Report({ report: r, now }: { report: SyncCheckReport; now: number }) {
  const time = formatTime(r.checkedAt);
  const counted = {
    notes: tn(r.documents, '{n} Notiz', '{n} Notizen', { n: count(r.documents) }),
    people: tn(r.people, '{n} Person', '{n} Personen', { n: count(r.people) }),
    files: tn(r.attachments, '{n} Anhang', '{n} Anhänge', { n: count(r.attachments) }),
    when: daysBetween(r.checkedAt, now) === 0 ? t('um {time}', { time }) : t('am {day}, {time}', { day: formatDay(r.checkedAt), time }),
  };
  const repaired = r.repaired > 0 && ` ${tn(r.repaired, '{n} Abweichung wurde behoben.', '{n} Abweichungen wurden behoben.', { n: count(r.repaired) })}`;
  const included = <p className="wl-hint">{t('Themen und der Papierkorb sind bei den Notizen mitgezählt.')}</p>;
  if (r.equal)
    return (
      <>
        <p>
          {t('Alles gleich: {notes}, {people}, {files}, geprüft {when}', counted)}
          {repaired && `.${repaired}`}
        </p>
        {included}
      </>
    );
  const titles = r.titles.map((title) => t('„{title}“', { title })).join(', ');
  return (
    <>
      <p>
        <strong>{outcome(r)}</strong>
        {titles && ` ${t('Darunter: {titles}', { titles })}`}
      </p>
      <p className="wl-hint">
        {t('Geprüft {when}: {notes}, {people}, {files}.', counted)}
        {repaired}
      </p>
      {included}
      <p className="wl-hint">
        {r.advice ??
          (r.differing > 0
            ? t('Versuche es mit „Alles neu abgleichen“. Hilft das nicht, speichere die Diagnose, damit sich der Fehler finden lässt. Sie enthält keine Inhalte deiner Notizen.')
            : t('„Jetzt vollständig prüfen“ zeigt, was abweicht, und behebt es meistens.'))}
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
  const { api, status, load, done } = common;
  const { busy, mine, run, failure } = useAction(common);
  const leave = async (left: string) => {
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
          : left,
      );
    return ok;
  };
  const alone = status.peers.length === 0;
  return (
    <section className="wl-sync__group" aria-labelledby="wl-sync-leave">
      <h2 id="wl-sync-leave" className="wl-tasks__heading">
        {alone ? t('Ausschalten') : t('Verlassen')}
      </h2>
      {alone ? (
        <>
          <p className="wl-hint">{t('Deine Notizen bleiben. Einschalten kannst du Sync jederzeit wieder.')}</p>
          <Button busy={busy} onClick={() => void leave(t('Sync ist ausgeschaltet.'))}>
            {mine ? t('Wird ausgeschaltet …') : t('Sync ausschalten')}
          </Button>
        </>
      ) : (
        <>
          <p className="wl-hint">{t('Der Verbund sind alle Geräte, die sich miteinander abgleichen. Verlassen schaltet Sync auf diesem Gerät aus.')}</p>
          <Confirm
            label={t('Verbund verlassen …')}
            name={t('Verbund verlassen')}
            question={t('Deine Notizen bleiben auf diesem Gerät. Was noch nicht abgeglichen ist, bleibt nur hier. Willst du später wieder dabei sein, geht das mit „Wieder verbinden“; ersetzt wird dabei nichts.')}
            yes={mine ? t('Wird verlassen …') : t('Ja, verlassen')}
            busy={busy}
            onYes={() => leave(t('Dieses Gerät hat den Verbund verlassen.'))}
          />
        </>
      )}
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
