import { useEffect, useId, useRef, useState } from 'react';
import type { SyncConnected, SyncConnectMode, SyncFailureKind, SyncFound, SyncJoinProgress, SyncPeerView, SyncStatus, SyncTarget, WeileApi } from '../api/types';
import { replacingLibrary } from '../lib/libraryReplaced';
import { clearLost, flushAll, unsavedTexts } from '../lib/pendingSaves';
import { count, errorKind, errorText } from '../lib/sync';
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
  /** Der Code stand schon da. */
  met: boolean;
  /** Hier wurde „Nein“ gedrückt. */
  declined: boolean;
}

type Step =
  | { at: 'choose'; error?: string }
  | { at: 'confirm'; place: Place; mode: SyncConnectMode }
  | { at: 'running'; place: Place; mode: SyncConnectMode }
  | { at: 'unsaved'; place: Place; mode: SyncConnectMode }
  | { at: 'failed'; place: Place; mode: SyncConnectMode; failed: Failed }
  /** Beigetreten; die Seite lädt gleich neu. */
  | { at: 'joined'; name: string };

interface Props {
  api: WeileApi;
  status: SyncStatus;
  /** „Wieder verbinden …“ zu diesem Gerät. */
  peer?: SyncPeerView;
  /** `notice`: was danach in der App stehen soll. */
  onClose: (notice?: string) => void;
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
export function SyncConnect({ api, status, peer, onClose, onBackups, reload }: Props) {
  const [step, setStep] = useState<Step>(() => first(status, peer));
  const [cancelling, setCancelling] = useState(false);
  const pairing = status.pairing && !status.pairing.incoming ? status.pairing : null;
  /** Wie sich das andere Gerät beim Koppeln nennt. */
  const met = useRef<string | null>(null);
  useEffect(() => {
    if (pairing) met.current = pairing.name;
  }, [pairing]);
  const declined = useRef(false);

  const run = async (place: Place, mode: SyncConnectMode, before?: () => Promise<unknown>) => {
    met.current = null;
    declined.current = false;
    setCancelling(false);
    setStep({ at: 'running', place, mode });
    await flushAll();
    if (unsavedTexts().length) return setStep({ at: 'unsaved', place, mode });
    let done: SyncConnected;
    try {
      await before?.();
      done = await replacingLibrary(
        api,
        () => api.syncConnect(place.target, mode),
        (r) => r.joined,
      );
    } catch (e) {
      const kind = errorKind(e);
      const stillPaired = (e as { stillPaired?: string | null } | null)?.stillPaired ?? null;
      if (kind === 'bad_address') return setStep({ at: 'choose', error: errorText(e) });
      if (kind === 'cancelled' && !stillPaired) {
        return onClose(mode === 'join' ? t('Abgebrochen. Auf diesem Gerät hat sich nichts geändert.') : t('Abgebrochen.'));
      }
      const named = { ...place, name: met.current ?? place.name };
      return setStep({ at: 'failed', place: named, mode, failed: { kind, text: errorText(e), stillPaired, met: met.current !== null, declined: declined.current } });
    }
    const name = met.current ?? place.name;
    if (!done.joined) return onClose(t('Mit „{name}“ verbunden. Beide Stände werden jetzt zusammengeführt.', { name }));
    keepJoined({ name, former: done.formerPeers });
    setStep({ at: 'joined', name });
    reload();
  };
  const cancel = () => {
    setCancelling(true);
    // `too_late`: Es läuft weiter; der Fortschritt sagt es.
    api.syncCancelConnect().catch(() => setCancelling(false));
  };
  const again = (s: { place: Place; mode: SyncConnectMode }) => void run(s.place, s.mode);

  switch (step.at) {
    case 'choose':
      return (
        <Choose
          status={status}
          peer={peer}
          error={step.error}
          onChoose={(place, mode) => setStep({ at: 'confirm', place, mode })}
          onClose={() => onClose()}
        />
      );
    case 'confirm': {
      const { place, mode } = step;
      const back = () => setStep({ at: 'choose' });
      const other = (next: SyncConnectMode) => setStep({ at: 'confirm', place, mode: next });
      return mode === 'join' ? (
        <ConfirmJoin key="join" status={status} name={place.name} onNext={() => again(step)} onBack={back} onClose={() => onClose()} />
      ) : (
        <ConfirmReconnect key="reconnect" place={place} onNext={() => again(step)} onBack={back} onJoin={() => other('join')} onClose={() => onClose()} />
      );
    }
    case 'running':
      if (pairing && !cancelling)
        return (
          <SyncPairing
            pairing={pairing}
            documents={status.documents}
            onAnswer={(ok) => {
              declined.current = !ok;
              void api.syncAnswerPairing(ok);
            }}
            onCancel={cancel}
            onHide={() => {}}
          />
        );
      return <SyncProgress name={met.current ?? step.place.name} joining={status.joining} cancelling={cancelling} onCancel={cancel} />;
    case 'joined':
      return (
        <SyncDialog title={t('Bibliothek von „{name}“ übernommen', { name: step.name })}>
          <p role="status">{t('Weile lädt neu …')}</p>
        </SyncDialog>
      );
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
          onJoin={() => setStep({ at: 'confirm', place: step.place, mode: 'join' })}
          onNewKey={() => void run(step.place, step.mode, () => api.syncNewKey())}
          onBackups={onBackups}
          onClose={() => onClose()}
        />
      );
  }
}

function first(status: SyncStatus, peer?: SyncPeerView): Step {
  const found = peer && status.found.find((f) => f.deviceId === peer.deviceId);
  if (!found) return { at: 'choose' };
  const place = placeOf(found);
  if (found.sameLibrary) return { at: 'confirm', place, mode: 'reconnect' };
  return { at: 'failed', place, mode: 'reconnect', failed: { kind: 'other_library', text: '', stillPaired: null, met: false, declined: false } };
}

const placeOf = (f: SyncFound): Place => ({ target: { kind: 'found', deviceId: f.deviceId }, name: f.name });

// ----------------------------------------------------------------------------------------- Gerät wählen

interface ChooseProps {
  status: SyncStatus;
  peer?: SyncPeerView;
  error?: string;
  onChoose: (place: Place, mode: SyncConnectMode) => void;
  onClose: () => void;
}

function Choose({ status, peer, error, onChoose, onClose }: ChooseProps) {
  const id = useId();
  const [address, setAddress] = useState('');
  const [mode, setMode] = useState<SyncConnectMode>(peer ? 'reconnect' : 'join');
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
                    ? t('Hat dieselbe Bibliothek: wieder verbinden, beide Stände werden zusammengeführt')
                    : t('Hat eine andere Bibliothek: Dieses Gerät übernimmt sie, die hiesige wird ersetzt')}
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
      <details className="wl-connect__manual" open={found.length === 0 || !!error || undefined}>
        <summary>{t('Adresse von Hand eingeben')}</summary>
        <form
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
              onChange={(e) => setAddress(e.target.value)}
            />
          </label>
          <p id={`${id}-hint`} className={error ? 'wl-hint wl-hint--error' : 'wl-hint'} role={error ? 'alert' : undefined}>
            {error ?? t('Sie steht auf dem anderen Gerät unter Sync, sobald dort „Gerät hinzufügen“ gedrückt ist.')}
          </p>
          <fieldset className="wl-connect__modes">
            <legend className="wl-visually-hidden">{t('Was soll geschehen?')}</legend>
            <label>
              <input type="radio" name={`${id}-mode`} checked={mode === 'join'} onChange={() => setMode('join')} />
              <span>
                <strong>{t('Beitreten')}</strong> <span className="wl-hint">{t('Dieses Gerät übernimmt die Bibliothek von dort; die hiesige wird ersetzt.')}</span>
              </span>
            </label>
            <label>
              <input type="radio" name={`${id}-mode`} checked={mode === 'reconnect'} onChange={() => setMode('reconnect')} />
              <span>
                <strong>{t('Wieder verbinden')}</strong> <span className="wl-hint">{t('Beide haben schon dieselbe Bibliothek; ersetzt wird nichts.')}</span>
              </span>
            </label>
          </fieldset>
          <div className="wl-connect__actions">
            <button type="submit" className="wl-btn wl-btn--primary" disabled={!text}>
              {t('Weiter')}
            </button>
          </div>
        </form>
      </details>
      <div className="wl-connect__actions">
        <button type="button" className="wl-btn" onClick={onClose}>
          {t('Abbrechen')}
        </button>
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

interface ConfirmJoinProps {
  status: SyncStatus;
  name: string;
  onNext: () => void;
  onBack: () => void;
  onClose: () => void;
}

function ConfirmJoin({ status, name, onNext, onBack, onClose }: ConfirmJoinProps) {
  const [sure, setSure] = useState(false);
  const n = status.documents;
  const some = { name, n: count(n) };
  return (
    <SyncDialog title={t('Bibliothek von „{name}“ übernehmen?', { name })} onEsc={onClose}>
      <Sides
        there={[t('„{name}“', { name }), t('Die Notizen bleiben.')]}
        here={[
          t('„{name}“ (dieses Gerät)', { name: status.name }),
          n === 0 ? t('Hier gibt es noch keine Notizen.') : tn(n, '{n} Notiz wird ersetzt.', '{n} Notizen werden ersetzt.', some),
        ]}
        replaced={n > 0}
      />
      <p>
        {n === 0
          ? t('Dieses Gerät übernimmt die Bibliothek von „{name}“. Was sonst hier liegt, etwa Personen, wird dabei ersetzt. Vorher legt Weile eine Sicherung „vor Sync“ an; sie steht auf diesem Gerät unter „Backups“ und wird nach 30 Tagen gelöscht.', { name })
          : tn(
              n,
              'Die {n} Notiz auf diesem Gerät wird durch die Bibliothek von „{name}“ ersetzt, samt Personen und Papierkorb. Vorher legt Weile eine Sicherung „vor Sync“ an; sie steht auf diesem Gerät unter „Backups“ und wird nach 30 Tagen gelöscht.',
              'Die {n} Notizen auf diesem Gerät werden durch die Bibliothek von „{name}“ ersetzt, samt Personen und Papierkorb. Vorher legt Weile eine Sicherung „vor Sync“ an; sie steht auf diesem Gerät unter „Backups“ und wird nach 30 Tagen gelöscht.',
              some,
            )}
      </p>
      {n > 0 && (
        <p className="wl-hint">
          {t('Sollen stattdessen die Notizen auf diesem Gerät bleiben? Dann brich ab, drücke hier „Gerät hinzufügen“ und auf „{name}“ „Mit einem Gerät verbinden …“.', { name })}
        </p>
      )}
      {n > 0 && (
        <label className="wl-help__check">
          <input type="checkbox" checked={sure} onChange={(e) => setSure(e.target.checked)} />
          {t('Verstanden')}
        </label>
      )}
      <p className="wl-hint">{pressThere(name)}</p>
      <Actions next={t('Weiter')} disabled={n > 0 && !sure} onNext={onNext} onBack={onBack} onClose={onClose} />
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
      <p className="wl-hint">{pressThere(name)}</p>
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
        return [tn(p.left, 'Noch {n} Anhang wird geladen …', 'Noch {n} Anhänge werden geladen …', { n: count(p.left) }), undefined, 1];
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
  mode: SyncConnectMode;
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
function Failure({ place: { name, target }, mode, failed, status, onAgain, onOther, onJoin, onNewKey, onBackups, onClose }: FailureProps) {
  const it = { name };
  const again = { label: t('Erneut versuchen'), run: onAgain };
  const other = { label: t('Anderes Gerät'), run: onOther };
  const others = status.peers.map((p) => p.name).filter((n) => n !== name);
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
            ? t('„{name}“ hat dieses Gerät entfernt. Zum Verbinden braucht es einen neuen Schlüssel. Damit enden auch seine Verbindungen mit {others}; diese Geräte müssen danach ebenfalls neu verbunden werden.', { name, others: others.join(', ') })
            : t('„{name}“ hat dieses Gerät entfernt. Zum Verbinden braucht es einen neuen Schlüssel. Deine Notizen bleiben.', it),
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
      default:
        return [failed.text, again];
    }
  })();
  const own = failed.kind !== null && text !== failed.text;
  return (
    <SyncDialog title={t('Nicht mit „{name}“ verbunden', it)} onEsc={onClose}>
      <p role="alert">{text}</p>
      {failed.stillPaired && <p>{t('Auf „{name}“ steht dieses Gerät schon in der Liste. Bitte entferne es dort von Hand.', { name: failed.stillPaired })}</p>}
      {mode === 'join' && failed.kind !== 'library_unavailable' && <p className="wl-hint">{t('Auf diesem Gerät hat sich nichts geändert.')}</p>}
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
}

function keepJoined(joined: Joined) {
  try {
    sessionStorage.setItem(JOINED, JSON.stringify(joined));
  } catch {
    // Dann fehlt nur der Hinweis.
  }
}

/** Einmal nach dem Neuladen. */
export function useJoined(): [Joined | null, () => void] {
  const [joined, setJoined] = useState<Joined | null>(() => {
    try {
      return JSON.parse(sessionStorage.getItem(JOINED) ?? 'null') as Joined | null;
    } catch {
      return null;
    }
  });
  useEffect(() => {
    try {
      sessionStorage.removeItem(JOINED);
    } catch {
      // siehe oben
    }
  }, []);
  return [joined, () => setJoined(null)];
}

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
