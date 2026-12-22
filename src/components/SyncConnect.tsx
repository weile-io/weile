import { useCallback, useEffect, useId, useRef, useState } from 'react';
import type { SyncConnected, SyncConnectMode, SyncFailureKind, SyncFound, SyncJoinProgress, SyncPeerView, SyncStatus, SyncTarget, WeileApi } from '../api/types';
import { replacingLibrary } from '../lib/libraryReplaced';
import { clearLost, flushAll, unsavedTexts } from '../lib/pendingSaves';
import { keepForReload, useKept } from '../lib/afterReload';
import { count, errorKind, errorText, useSync } from '../lib/sync';
import { t, tn } from '../i18n';
import { formatSize } from './BackupSettings';
import { CopyUnsaved } from './CopyUnsaved';
import { SyncDialog, SyncPairing } from './SyncPairing';

/** Das andere Gerät. */
interface Place {
  target: SyncTarget;
  /** Sein Name, oder die eingegebene Adresse. */
  name: string;
}

interface Failed {
  kind: SyncFailureKind | null;
  text: string;
  /** Auf dem Gerät mit diesem Namen steht dieses noch in der Liste. */
  stillPaired: string | null;
  /** Kennung des gekoppelten Geräts, das abgewiesen hat. */
  peer: string | null;
  /** Der Code stand schon da. */
  met: boolean;
  /** Hier wurde „Nein“ gedrückt. */
  declined: boolean;
  /** Die Bibliothek ist nachweislich noch die alte. */
  unchanged: boolean;
}

/** Ein Versuch. `documents`: so viele Notizen gab der Nutzer zum Ersetzen frei (nur beim Beitritt). */
interface Attempt {
  place: Place;
  mode: SyncConnectMode;
  documents: number | null;
}

type Step =
  | { at: 'choose'; error?: string }
  /** `asked` zählt die Rückfragen; `grown`: Seit der vorigen kamen Notizen dazu. */
  | { at: 'join'; place: Place; asked: number; grown: boolean }
  | { at: 'reconnect'; place: Place }
  | ({ at: 'running' } & Attempt)
  | ({ at: 'unsaved' } & Attempt)
  | ({ at: 'failed'; failed: Failed } & Attempt)
  /** Beigetreten; die Seite lädt gleich neu. */
  | { at: 'joined'; name: string };

/** Von Hand eingegeben; bleibt über alle Schritte erhalten. */
interface Manual {
  address: string;
  mode: SyncConnectMode;
  open: boolean;
}

interface Props {
  api: WeileApi;
  status: SyncStatus;
  /** „Wieder verbinden …“ zu diesem Gerät. */
  peer?: SyncPeerView;
  /** Ein Versuch beginnt: Meldungen von früheren sind überholt. */
  onStart: () => void;
  /** `notice`: was danach in der App stehen soll; `connected`: mit diesem Gerät besteht jetzt eine Verbindung. */
  onClose: (notice?: string, connected?: string) => void;
  onBackups: () => void;
  /** Nach einem Beitritt: Oberfläche neu laden. */
  reload: () => void;
}

/**
 * Mit einem anderen Gerät verbinden: Gerät wählen, Folgen bestätigen, Code vergleichen, Fortschritt.
 *
 * Das wichtigste ist die Richtung: Wer beitritt, verliert seine bisherige Bibliothek (bis auf eine
 * Sicherung). Bevor etwas an das andere Gerät geht, steht deshalb da, wessen Notizen bleiben.
 *
 * Solange der Dialog da ist, ist die App darunter gesperrt (`inert` und Tastenkürzel, siehe App): vom
 * Speichern vor dem Beitritt bis zum Neuladen darf niemand mehr in die alte Bibliothek schreiben.
 */
export function SyncConnect({ api, status, peer, onStart, onClose, onBackups, reload }: Props) {
  const { load, adopt } = useSync(api);
  // Zahl der Notizen und gefundene Geräte: Bisher las sie nur ein Ereignis des Abgleichs neu.
  useEffect(() => void load(), [load]);
  const [step, setStep] = useState<Step>(() => first(status, peer));
  const [manual, setManual] = useState<Manual>({ address: '', mode: peer ? 'reconnect' : 'join', open: status.found.length === 0 });
  const [cancelling, setCancelling] = useState(false);
  const pairing = status.pairing && !status.pairing.incoming ? status.pairing : null;
  /** Wie sich das andere Gerät beim Koppeln nennt. */
  const met = useRef<string | null>(null);
  useEffect(() => {
    if (pairing) met.current = pairing.name;
  }, [pairing]);
  const declined = useRef(false);
  /** Abgebrochen, bevor der Befehl lief; danach weiß es das Backend. */
  const cancelled = useRef(false);
  const started = useRef(false);

  const askJoin = (place: Place, grown = false) => setStep((s) => ({ at: 'join', place, grown, asked: s.at === 'join' ? s.asked + 1 : 0 }));

  const run = async (attempt: Attempt, before?: () => Promise<unknown>) => {
    const { place, mode, documents } = attempt;
    met.current = null;
    declined.current = false;
    cancelled.current = false;
    started.current = false;
    setCancelling(false);
    onStart();
    setStep({ at: 'running', ...attempt });
    const stopped = mode === 'join' ? t('Abgebrochen. Auf diesem Gerät hat sich nichts geändert.') : t('Abgebrochen.');
    await flushAll();
    if (cancelled.current) return onClose(stopped);
    if (unsavedTexts().length) return setStep({ at: 'unsaved', ...attempt });
    const joined = (name: string, former: string[], problem?: string) => {
      keepJoined({ name, former, problem });
      setStep({ at: 'joined', name });
      reload();
    };
    let done: SyncConnected;
    try {
      if (before) {
        await before();
        if (cancelled.current) return onClose(t('Abgebrochen. Dieses Gerät hat aber schon einen neuen Schlüssel; verbinde deine Geräte neu.'));
      }
      started.current = true;
      done = await replacingLibrary(
        api,
        () => api.syncConnect(place.target, mode, documents ?? undefined),
        (r) => r.joined,
      );
    } catch (e) {
      const kind = errorKind(e);
      const { stillPaired = null, peer: refusedBy = null } = (e ?? {}) as { stillPaired?: string | null; peer?: string | null };
      const name = met.current ?? place.name;
      const replaced = mode === 'join' && started.current ? await wasReplaced(api) : false;
      if (replaced) return joined(name, stillPaired ? [stillPaired] : [], errorText(e));
      if (kind === 'more_notes') return askJoin(place, true);
      if (kind === 'bad_address') return setStep({ at: 'choose', error: errorText(e) });
      if (kind === 'cancelled' && !stillPaired) return onClose(replaced === false ? stopped : t('Abgebrochen.'));
      const unchanged = mode === 'join' && replaced === false && kind !== 'library_unavailable';
      return setStep({
        at: 'failed',
        ...attempt,
        place: { ...place, name },
        failed: { kind, text: errorText(e), stillPaired, peer: refusedBy, met: met.current !== null, declined: declined.current, unchanged },
      });
    }
    const name = met.current ?? place.name;
    if (!done.joined) return onClose(t('Mit „{name}“ verbunden. Beide Stände werden jetzt zusammengeführt.', { name }), name);
    joined(name, done.formerPeers);
  };

  const stop = useCallback(() => {
    // `too_late`: Es läuft weiter; der Fortschritt sagt es.
    api.syncCancelConnect().catch(() => setCancelling(false));
  }, [api]);
  const cancel = () => {
    setCancelling(true);
    if (started.current) stop();
    else cancelled.current = true;
  };
  // Kommt nach dem Abbrechen noch ein Code, war der Abbruch schneller als der Beginn: noch einmal.
  const late = cancelling && step.at === 'running' ? pairing?.code : undefined;
  useEffect(() => {
    if (late) stop();
  }, [late, stop]);
  const again = ({ place, mode, documents }: Attempt) => void run({ place, mode, documents });

  switch (step.at) {
    case 'choose':
      return (
        <Choose
          status={status}
          peer={peer}
          error={step.error}
          manual={manual}
          onManual={(m) => setManual((old) => ({ ...old, ...m }))}
          onChoose={(place, mode) => (mode === 'join' ? askJoin(place) : setStep({ at: 'reconnect', place }))}
          onClose={() => onClose()}
        />
      );
    case 'join':
      return (
        <ConfirmJoin
          key={step.asked}
          api={api}
          own={status.name}
          name={step.place.name}
          grown={step.grown}
          adopt={adopt}
          onNext={(documents) => again({ place: step.place, mode: 'join', documents })}
          onBack={() => setStep({ at: 'choose' })}
          onClose={() => onClose()}
        />
      );
    case 'reconnect':
      return (
        <ConfirmReconnect
          place={step.place}
          onNext={() => again({ place: step.place, mode: 'reconnect', documents: null })}
          onBack={() => setStep({ at: 'choose' })}
          onJoin={() => askJoin(step.place)}
          onClose={() => onClose()}
        />
      );
    case 'running':
      if (pairing && !cancelling)
        return (
          <SyncPairing
            pairing={pairing}
            documents={step.documents ?? status.documents}
            onAnswer={async (ok) => {
              await api.syncAnswerPairing(ok);
              declined.current = !ok;
            }}
            onCancel={cancel}
            onHide={() => {}}
          />
        );
      return <SyncProgress name={met.current ?? step.place.name} joining={status.joining} cancelling={cancelling} onCancel={cancel} />;
    case 'joined':
      return <Joining name={step.name} reload={reload} />;
    case 'unsaved':
      return (
        <SyncDialog title={t('Noch nicht alles gespeichert')} onEsc={() => onClose()}>
          <p role="alert">{t('Ein Text ließ sich nicht speichern. Deshalb wurde nichts begonnen. Kopiere ihn, damit er nicht verloren geht, und versuche es dann noch einmal.')}</p>
          <div className="wl-connect__actions">
            <CopyUnsaved onCopied={clearLost} />
            <button type="button" className="wl-btn" onClick={() => again(step)}>
              {t('Erneut versuchen')}
            </button>
            <button type="button" className="wl-btn" onClick={() => onClose()}>
              {t('Schließen')}
            </button>
          </div>
        </SyncDialog>
      );
    case 'failed':
      return (
        <Failure
          key={step.failed.text}
          {...step}
          status={status}
          onAgain={() => again(step)}
          onOther={() => setStep({ at: 'choose' })}
          onJoin={() => askJoin(step.place)}
          onNewKey={() => void run({ place: step.place, mode: step.mode, documents: step.documents }, () => api.syncNewKey())}
          onBackups={onBackups}
          onClose={() => onClose()}
        />
      );
  }
}

/** Zeigt dieses Fenster inzwischen eine ersetzte Bibliothek? `null`: gerade nicht zu erfahren. */
async function wasReplaced(api: WeileApi): Promise<boolean | null> {
  try {
    const [status, mine] = await Promise.all([api.syncStatus(), api.libraryGeneration()]);
    return status?.generation == null ? null : status.generation > mine;
  } catch {
    return null;
  }
}

/** So lange darf das Neuladen dauern, bevor es einen Knopf dafür gibt. */
const RELOAD_MS = 5000;

function Joining({ name, reload }: { name: string; reload: () => void }) {
  const [late, setLate] = useState(false);
  useEffect(() => {
    const timer = setTimeout(() => setLate(true), RELOAD_MS);
    return () => clearTimeout(timer);
  }, []);
  return (
    <SyncDialog title={t('Bibliothek von „{name}“ übernommen', { name })}>
      <p role="status">{late ? t('Das Neuladen dauert länger als sonst. Lade von Hand neu, um weiterzuarbeiten.') : t('Weile lädt neu …')}</p>
      {late && (
        <div className="wl-connect__actions">
          <button type="button" className="wl-btn wl-btn--primary" onClick={reload}>
            {t('Neu laden')}
          </button>
        </div>
      )}
    </SyncDialog>
  );
}

function first(status: SyncStatus, peer?: SyncPeerView): Step {
  const found = peer && status.found.find((f) => f.deviceId === peer.deviceId);
  if (!found) return { at: 'choose' };
  const place = placeOf(found);
  if (found.sameLibrary) return { at: 'reconnect', place };
  const failed = { kind: 'other_library' as const, text: '', stillPaired: null, peer: null, met: false, declined: false, unchanged: false };
  return { at: 'failed', place, mode: 'reconnect', documents: null, failed };
}

const placeOf = (f: SyncFound): Place => ({ target: { kind: 'found', deviceId: f.deviceId }, name: f.name });

// ----------------------------------------------------------------------------------------- Gerät wählen

interface ChooseProps {
  status: SyncStatus;
  peer?: SyncPeerView;
  error?: string;
  manual: Manual;
  onManual: (change: Partial<Manual>) => void;
  onChoose: (place: Place, mode: SyncConnectMode) => void;
  onClose: () => void;
}

function Choose({ status, peer, error, manual: { address, mode, open }, onManual, onClose, onChoose }: ChooseProps) {
  const id = useId();
  const connected = new Set(status.peers.filter((p) => p.connected).map((p) => p.deviceId));
  const found = status.found.filter((f) => !connected.has(f.deviceId));
  const text = address.trim();
  return (
    <SyncDialog title={t('Mit einem Gerät verbinden')} onEsc={onClose}>
      {peer && <p>{t('„{name}“ hat neu angefangen oder ist gerade nicht im Netz. Wähle es aus der Liste, falls es dort steht, oder gib seine Adresse ein.', { name: peer.name })}</p>}
      {found.length > 0 ? (
        <ul className="wl-connect__found" aria-label={t('Geräte im Netz')}>
          {found.map((f) => (
            <li key={f.deviceId}>
              <button type="button" className="wl-connect__device" onClick={() => onChoose(placeOf(f), f.sameLibrary ? 'reconnect' : 'join')}>
                <strong>{f.name}</strong>
                <span className="wl-hint">
                  {f.sameLibrary
                    ? t('Hat dieselbe Bibliothek: Beide Stände werden zusammengeführt')
                    : t('Hat eine andere Bibliothek: Die Notizen hier werden ersetzt')}
                </span>
              </button>
            </li>
          ))}
        </ul>
      ) : (
        <p className="wl-hint">
          {status.discoveryError ? t('Geräte finden sich hier nicht von selbst. Gib die Adresse des anderen Geräts ein.') : t('Im Netz ist gerade kein anderes Gerät zu finden. Ist Sync dort eingeschaltet, erscheint es hier von selbst.')}
        </p>
      )}
      <details className="wl-connect__manual" open={open} onToggle={(e) => onManual({ open: e.currentTarget.open })}>
        <summary>{t('Adresse von Hand eingeben')}</summary>
        <form
          id={`${id}-form`}
          onSubmit={(e) => {
            e.preventDefault();
            if (text) onChoose({ target: { kind: 'address', text }, name: text }, mode);
          }}
        >
          <label className="wl-field" htmlFor={id}>
            <span className="wl-label">{t('Adresse des anderen Geräts')}</span>
            <input
              id={id}
              className="wl-input"
              value={address}
              placeholder="192.168.1.5"
              spellCheck={false}
              autoComplete="off"
              aria-invalid={!!error || undefined}
              aria-describedby={`${id}-hint`}
              onChange={(e) => onManual({ address: e.target.value })}
            />
          </label>
          <p id={`${id}-hint`} className={error ? 'wl-hint wl-hint--error' : 'wl-hint'} role={error ? 'alert' : undefined}>
            {error ?? t('Sie steht auf dem anderen Gerät unter Sync, sobald dort „Gerät hinzufügen“ gedrückt ist.')}
          </p>
          <fieldset className="wl-connect__modes">
            <legend className="wl-visually-hidden">{t('Was soll geschehen?')}</legend>
            <label>
              <input type="radio" name={`${id}-mode`} checked={mode === 'join'} onChange={() => onManual({ mode: 'join' })} />
              <span>
                <strong>{t('Beitreten')}</strong> <span className="wl-hint">{t('Dieses Gerät übernimmt die Bibliothek von dort; die hiesige wird ersetzt.')}</span>
              </span>
            </label>
            <label>
              <input type="radio" name={`${id}-mode`} checked={mode === 'reconnect'} onChange={() => onManual({ mode: 'reconnect' })} />
              <span>
                <strong>{t('Wieder verbinden')}</strong> <span className="wl-hint">{t('Beide haben schon dieselbe Bibliothek; ersetzt wird nichts.')}</span>
              </span>
            </label>
          </fieldset>
        </form>
      </details>
      <div className="wl-connect__actions">
        <button type="button" className="wl-btn" onClick={onClose}>
          {t('Abbrechen')}
        </button>
        {open && (
          <button type="submit" form={`${id}-form`} className="wl-btn wl-btn--primary" disabled={!text}>
            {t('Weiter')}
          </button>
        )}
      </div>
    </SyncDialog>
  );
}

// ------------------------------------------------------------------------------------------- Bestätigen

const pressThere = (name: string) => t('Auf „{name}“ muss jetzt „Gerät hinzufügen“ gedrückt sein.', { name });

/** Die Notizen beider Geräte und was mit ihnen geschieht. */
function Sides({ there, here, replaced }: { there: [string, string]; here: [string, string]; replaced: boolean }) {
  return (
    <dl className="wl-connect__sides">
      <div>
        <dt>{there[0]}</dt>
        <dd>{there[1]}</dd>
      </div>
      <div className={replaced ? 'wl-connect__replaced' : undefined}>
        <dt>{here[0]}</dt>
        <dd>{here[1]}</dd>
      </div>
    </dl>
  );
}

/** Wie oft und in welchem Abstand nach der Zahl gefragt wird, solange die Bibliothek gesperrt ist. */
const COUNT_TRIES = 20;
const COUNT_EVERY_MS = 300;

interface ConfirmJoinProps {
  api: WeileApi;
  /** Name dieses Geräts. */
  own: string;
  name: string;
  /** Seit der vorigen Rückfrage kamen Notizen dazu. */
  grown: boolean;
  adopt: (status: SyncStatus | null) => void;
  onNext: (documents: number) => void;
  onBack: () => void;
  onClose: () => void;
}

/** Fragt erst, wenn die Zahl der Notizen frisch gelesen ist: Eine alte 0 ließe die Warnung verschwinden. */
function ConfirmJoin({ api, own, name, grown, adopt, onNext, onBack, onClose }: ConfirmJoinProps) {
  const [n, setN] = useState<number | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [round, setRound] = useState(0);
  const [sure, setSure] = useState(false);
  useEffect(() => {
    let alive = true;
    const read = async () => {
      for (let i = 0; i < COUNT_TRIES && alive; i++) {
        const status = await api.syncStatus();
        // Ohne `generation` war die Bibliothek gesperrt, und die Zahl ist von früher.
        if (alive && status && status.generation !== null) {
          adopt(status);
          return setN(status.documents);
        }
        await new Promise((r) => setTimeout(r, COUNT_EVERY_MS));
      }
      throw new Error(t('Die Bibliothek ist gerade gesperrt.'));
    };
    read().catch((e) => alive && setFailure(errorText(e)));
    return () => {
      alive = false;
    };
  }, [api, adopt, round]);
  const title = t('Bibliothek von „{name}“ übernehmen?', { name });
  if (n === null)
    return (
      <SyncDialog title={title} onEsc={onClose}>
        {failure ? (
          <p role="alert">{t('Weile konnte die Notizen auf diesem Gerät nicht zählen: {e}', { e: failure })}</p>
        ) : (
          <p>{t('Die Notizen auf diesem Gerät werden gezählt …')}</p>
        )}
        <div className="wl-connect__actions">
          <button type="button" className="wl-btn" onClick={onClose}>
            {t('Abbrechen')}
          </button>
          {failure && (
            <button
              type="button"
              className="wl-btn wl-btn--primary"
              onClick={() => {
                setFailure(null);
                setRound((r) => r + 1);
              }}
            >
              {t('Erneut versuchen')}
            </button>
          )}
        </div>
      </SyncDialog>
    );
  return (
    <SyncDialog title={title} onEsc={onClose}>
      {grown && <p role="alert">{t('Inzwischen sind auf diesem Gerät Notizen dazugekommen. Bitte bestätige noch einmal.')}</p>}
      <Sides
        there={[t('„{name}“', { name }), t('Die Notizen bleiben.')]}
        here={[
          t('„{name}“ (dieses Gerät)', { name: own }),
          n === 0 ? t('Hier gibt es noch keine Notizen.') : tn(n, '{n} Notiz wird ersetzt.', '{n} Notizen werden ersetzt.', { n: count(n) }),
        ]}
        replaced={n > 0}
      />
      <p>
        {t('Die Bibliothek von „{name}“ tritt an die Stelle der hiesigen, samt Personen und Papierkorb. Vorher legt Weile eine Sicherung „vor Sync“ an; sie steht auf diesem Gerät unter „Backups“ und wird nach 30 Tagen gelöscht.', { name })}
      </p>
      {n > 0 && (
        <p className="wl-hint">
          {t('Sollen die Notizen hier bleiben? Dann brich ab und verbinde andersherum: hier „Gerät hinzufügen“, auf „{name}“ „Mit einem Gerät verbinden …“.', { name })}
        </p>
      )}
      <p>{pressThere(name)}</p>
      {n > 0 && (
        <label className="wl-help__check">
          <input type="checkbox" checked={sure} onChange={(e) => setSure(e.target.checked)} />
          {t('Verstanden')}
        </label>
      )}
      <Actions next={t('Weiter')} disabled={n > 0 && !sure} onNext={() => onNext(n)} onBack={onBack} onClose={onClose} />
    </SyncDialog>
  );
}

interface ConfirmReconnectProps {
  place: Place;
  onNext: () => void;
  onBack: () => void;
  onJoin: () => void;
  onClose: () => void;
}

function ConfirmReconnect({ place: { name, target }, onNext, onBack, onJoin, onClose }: ConfirmReconnectProps) {
  return (
    <SyncDialog title={t('Wieder mit „{name}“ verbinden', { name })} onEsc={onClose}>
      <p>
        {target.kind === 'found'
          ? t('„{name}“ und dieses Gerät haben dieselbe Bibliothek. Wieder verbinden: Beide Stände werden zusammengeführt, ersetzt wird nichts.', { name })
          : t('Wieder verbinden: Beide Stände werden zusammengeführt, ersetzt wird nichts. Hat das andere Gerät eine andere Bibliothek, sagt Weile das, bevor etwas geschieht.')}
      </p>
      <p>{pressThere(name)}</p>
      {target.kind === 'found' && (
        <details className="wl-sync__details">
          <summary>{t('Dieses Gerät hat eine alte Kopie der Bibliothek?')}</summary>
          <p>{t('Dann tritt neu bei: Die Bibliothek hier wird durch die von „{name}“ ersetzt.', { name })}</p>
          <button type="button" className="wl-btn wl-btn--small" onClick={onJoin}>
            {t('Neu beitreten …')}
          </button>
        </details>
      )}
      <Actions next={t('Wieder verbinden')} onNext={onNext} onBack={onBack} onClose={onClose} />
    </SyncDialog>
  );
}

function Actions({ next, disabled = false, onNext, onBack, onClose }: { next: string; disabled?: boolean; onNext: () => void; onBack: () => void; onClose: () => void }) {
  return (
    <div className="wl-connect__actions">
      <button type="button" className="wl-btn wl-btn--quiet" onClick={onBack}>
        {t('Anderes Gerät')}
      </button>
      <span className="wl-spacer" />
      <button type="button" className="wl-btn" onClick={onClose}>
        {t('Abbrechen')}
      </button>
      <button type="button" className="wl-btn wl-btn--primary" disabled={disabled} onClick={onNext}>
        {next}
      </button>
    </div>
  );
}

// ------------------------------------------------------------------------------------------ Fortschritt

interface ProgressProps {
  /** `null`: nach einem Neuladen des Fensters nicht mehr bekannt. */
  name: string | null;
  joining: SyncJoinProgress | null;
  cancelling: boolean;
  onCancel: () => void;
}

/** Was gerade geschieht. Abbrechen geht, bis die Bibliothek ersetzt wird. */
export function SyncProgress({ name: known, joining, cancelling, onCancel }: ProgressProps) {
  const p = joining ?? { phase: 'waiting_for_code' as const };
  const [text, value, max] = ((): [string, number | undefined, number] => {
    switch (p.phase) {
      case 'waiting_for_code':
        return [t('Verbindet …'), undefined, 1];
      case 'snapshot':
        if (p.total === 0) return [t('Das andere Gerät bereitet seine Bibliothek vor …'), undefined, 1];
        return [t('Wird geladen: {done} von {total}', { done: formatSize(p.done), total: formatSize(p.total) }), p.done, p.total];
      case 'replacing':
        return [t('Die bisherige Bibliothek wird gesichert und ersetzt. Das lässt sich nicht mehr abbrechen.'), undefined, 1];
      case 'attachments':
        if (p.total === 0) return [tn(p.left, 'Noch {n} Anhang wird geladen …', 'Noch {n} Anhänge werden geladen …', { n: count(p.left) }), undefined, 1];
        return [
          tn(p.left, 'Noch {n} Anhang wird geladen: {done} von {total}', 'Noch {n} Anhänge werden geladen: {done} von {total}', { n: count(p.left), done: formatSize(p.done), total: formatSize(p.total) }),
          p.done,
          p.total,
        ];
    }
  })();
  const cancellable = p.phase === 'waiting_for_code' || p.phase === 'snapshot';
  return (
    <SyncDialog title={known ? t('Verbinden mit „{name}“', { name: known }) : t('Verbinden')}>
      <p>{cancelling && cancellable ? t('Wird abgebrochen …') : text}</p>
      <progress className="wl-connect__bar" value={cancelling ? undefined : value} max={max} aria-label={t('Fortschritt')} />
      {/* Nur Abschnitte vorlesen, nicht jede Zahl. */}
      <span className="wl-visually-hidden" role="status">
        {p.phase === 'snapshot' ? t('Die Bibliothek wird geladen') : p.phase === 'attachments' ? t('Anhänge werden geladen') : text}
      </span>
      {p.phase === 'attachments' && <p className="wl-hint">{t('Die Bibliothek ist schon da. Beendest du Weile jetzt, kommen die übrigen Anhänge beim nächsten Start.')}</p>}
      {cancellable && (
        <div className="wl-connect__actions">
          <button type="button" className="wl-btn" disabled={cancelling} onClick={onCancel}>
            {t('Abbrechen')}
          </button>
        </div>
      )}
    </SyncDialog>
  );
}

// ------------------------------------------------------------------------------------------- Gescheitert

interface FailureProps {
  place: Place;
  failed: Failed;
  status: SyncStatus;
  onAgain: () => void;
  onOther: () => void;
  onJoin: () => void;
  onNewKey: () => void;
  onBackups: () => void;
  onClose: () => void;
}

/** Was schiefging und der nächste Schritt; jede Ursache hat ihren eigenen. */
function Failure({ place: { name, target }, failed, status, onAgain, onOther, onJoin, onNewKey, onBackups, onClose }: FailureProps) {
  const it = { name };
  const again = { label: t('Erneut versuchen'), run: onAgain };
  const other = { label: t('Anderes Gerät'), run: onOther };
  // Nach der Kennung: Zwei Geräte können gleich heißen, und von Hand gewählt ist der Name eine Adresse.
  const chosen = target.kind === 'found' ? target.deviceId : null;
  const others = status.peers.filter((p) => p.deviceId !== (failed.peer ?? chosen)).map((p) => p.name);
  const [text, ...ways] = ((): [string, ...{ label: string; run: () => void }[]] => {
    switch (failed.kind) {
      case 'other_library':
        return [
          t('„{name}“ hat eine andere Bibliothek, und zwei verschiedene lassen sich nicht zusammenführen. Dieses Gerät kann stattdessen die Bibliothek von „{name}“ übernehmen.', it),
          { label: t('Beitreten …'), run: onJoin },
        ];
      case 'pairing_closed':
        return [t('„{name}“ nimmt gerade keine Verbindung an. Drücke auf „{name}“ zuerst „Gerät hinzufügen“, dann hier „Erneut versuchen“.', it), again];
      case 'peer_removed':
        return [
          t('Dieses Gerät hat „{name}“ früher entfernt, und das ist endgültig. Wähle auf „{name}“ unter Sync, „Erweitert“, „Neuen Schlüssel erzeugen …“, drücke dort „Gerät hinzufügen“ und versuche es hier noch einmal.', it),
          again,
        ];
      case 'removed':
        return [
          others.length
            ? t('„{name}“ hat dieses Gerät entfernt. Dieses Gerät braucht einen neuen Schlüssel. Damit enden auch die Verbindungen dieses Geräts mit {names}.', { name, names: others.join(', ') })
            : t('„{name}“ hat dieses Gerät entfernt. Dieses Gerät braucht einen neuen Schlüssel. Deine Notizen bleiben.', it),
          { label: t('Neuen Schlüssel erzeugen und verbinden'), run: onNewKey },
        ];
      case 'peer_busy':
        return [t('„{name}“ verbindet sich gerade schon mit einem Gerät. Warte einen Augenblick und versuche es dann noch einmal.', it), again];
      case 'busy':
        return [t('Weile verbindet hier gerade schon ein Gerät oder wechselt die Bibliothek. Warte, bis das fertig ist.'), again];
      case 'unreachable':
        if (failed.met) return [t('Die Verbindung zu „{name}“ ist abgerissen. Achte darauf, dass beide Geräte an und im selben Netz bleiben, und versuche es noch einmal.', it), again];
        return target.kind === 'found'
          ? [t('„{name}“ antwortet nicht. Sind beide Geräte im selben Netz, läuft Sync dort, und lässt die Firewall Weile durch?', it), again, other]
          : [t('Unter „{name}“ antwortet niemand. Stimmt die Adresse? Sie steht auf dem anderen Gerät unter Sync, sobald dort „Gerät hinzufügen“ gedrückt ist. Beide Geräte müssen im selben Netz sein, und die Firewall muss Weile durchlassen.', it), again, { ...other, label: t('Adresse ändern') }];
      case 'not_found':
        return [t('„{name}“ meldet sich nicht mehr im Netz. Ist Weile dort noch offen? Sonst gib seine Adresse von Hand ein.', it), again, other];
      case 'declined':
        return failed.declined
          ? [t('Du hast den Code abgelehnt, deshalb wurde nichts verbunden. Zeigten die beiden Geräte verschiedene Codes, war vielleicht ein anderes Gerät im Netz gemeint: Prüfe die Auswahl und versuche es noch einmal.'), again, other]
          : [t('Auf „{name}“ wurde abgebrochen, deshalb wurde nichts verbunden. Drücke dort noch einmal „Gerät hinzufügen“ und versuche es dann erneut.', it), again];
      case 'pairing_timed_out':
        return [t('Der Code wurde nicht rechtzeitig auf beiden Geräten bestätigt; dafür sind zwei Minuten Zeit. Drücke auf „{name}“ noch einmal „Gerät hinzufügen“ und versuche es dann erneut.', it), again];
      case 'backup_unavailable':
        return [
          t('Der Ordner für Sicherungen ist nicht erreichbar, und ohne Sicherung ersetzt Weile nichts. Schließe das Laufwerk an oder wähle unter „Backups“ einen anderen Ordner.'),
          again,
          { label: t('Backups öffnen'), run: onBackups },
        ];
      case 'keychain_unavailable':
        return [t('Weile kommt nicht an den Schlüsselbund dieses Rechners und kann den Schlüssel für Sync nicht ablegen. Entsperre den Schlüsselbund oder erlaube den Zugriff und versuche es dann noch einmal.'), again];
      // Der Text vom Kern nennt das Gerät, das zu aktualisieren ist; vorher hilft kein weiterer Versuch.
      case 'version_mismatch':
        return [failed.text];
      case 'key_conflict':
        return chosen && status.peers.some((p) => p.deviceId === chosen)
          ? [t('„{name}“ steht hier noch mit einem früheren Schlüssel in der Liste. Schließe diesen Dialog, entferne „{name}“ unter „Geräte“ und verbinde dann noch einmal.', it)]
          : [failed.text, again];
      case 'damaged':
        return [
          t('Die Bibliothek auf diesem Gerät ist beschädigt. Damit sich der Schaden nicht verbreitet, verbindet Weile sie nicht. Hole unter „Backups“ einen früheren Stand zurück.'),
          { label: t('Backups öffnen'), run: onBackups },
        ];
      case 'interrupted':
        return [t('Das wurde unterbrochen, etwa durch einen Wechsel der Einstellungen. Warte einen Augenblick und versuche es dann noch einmal.'), again];
      default:
        return [failed.text, again];
    }
  })();
  const own = failed.kind !== null && text !== failed.text;
  return (
    <SyncDialog title={t('Nicht mit „{name}“ verbunden', it)} onEsc={onClose}>
      <p role="alert">{text}</p>
      {failed.stillPaired && <p>{t('Auf „{name}“ steht dieses Gerät schon in der Liste. Bitte entferne es dort von Hand.', { name: failed.stillPaired })}</p>}
      {failed.unchanged && <p className="wl-hint">{t('Auf diesem Gerät hat sich nichts geändert.')}</p>}
      {own && failed.text && (
        <details className="wl-sync__details">
          <summary>{t('Einzelheiten')}</summary>
          <p>{failed.text}</p>
        </details>
      )}
      <div className="wl-connect__actions">
        <button type="button" className="wl-btn" onClick={onClose}>
          {t('Schließen')}
        </button>
        <span className="wl-spacer" />
        {ways
          .map((w, i) => (
            <button key={w.label} type="button" className={i === 0 ? 'wl-btn wl-btn--primary' : 'wl-btn'} onClick={w.run}>
              {w.label}
            </button>
          ))
          .reverse()}
      </div>
    </SyncDialog>
  );
}

// -------------------------------------------------------------------------------- Nach dem Neuladen

const JOINED = 'weile-joined';

/** Was nach einem Beitritt zu sagen ist. Nicht in der Bibliothek: Es gilt nur für dieses Fenster. */
export interface Joined {
  name: string;
  /** Geräte, auf denen dieses noch unter seiner alten Kennung steht. */
  former: string[];
  /** Was nach dem Ersetzen schiefging. */
  problem?: string;
}

const keepJoined = (joined: Joined) => keepForReload(JOINED, joined);

/** Einmal nach dem Neuladen. */
export const useJoined = () => useKept<Joined>(JOINED);

export function JoinedNotice({ joined, onBackups, onClose }: { joined: Joined; onBackups: () => void; onClose: () => void }) {
  return (
    <div className="wl-notice wl-notice--app" role="status">
      <span>
        {t('Dieses Gerät hat die Bibliothek von „{name}“ übernommen. Was vorher hier war, steht unter „Backups“ als „vor Sync“ und bleibt dort 30 Tage.', { name: joined.name })}
        {joined.former.length > 0 && (
          <>
            {' '}
            {t('In der Geräteliste von {names} steht noch ein alter Eintrag dieses Geräts. Bitte entferne ihn dort.', { names: joined.former.join(', ') })}
          </>
        )}
        {joined.problem && <> {t('Danach ging etwas schief: {e} Fehlt etwas, hilft „Wieder verbinden“ unter Sync.', { e: joined.problem })}</>}
      </span>
      <button type="button" className="wl-btn" onClick={onBackups}>
        {t('Backups öffnen')}
      </button>
      <button type="button" className="wl-btn wl-btn--quiet" aria-label={t('Hinweis schließen')} onClick={onClose}>
        ×
      </button>
    </div>
  );
}
