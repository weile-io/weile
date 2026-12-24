// Zustand des Abgleichs für die Oberfläche: ein gemeinsamer Stand je API (`useSync`) und daraus eine
// Zeile in einfachen Worten (`syncLine`), für die Ansicht „Sync“, die Einstellungen und die Kopfzeile.

import { useSyncExternalStore } from 'react';
import type { SyncCheckReport, SyncFailureKind, SyncPeerView, SyncStatus, WeileApi } from '../api/types';
import { dateLocale, t, tn } from '../i18n';
import { DAY, HOUR, MINUTE } from './time';

/** Ab so viel Unterschied stört eine falsch gehende Uhr das Zusammenführen. */
export const CLOCK_SKEW_MS = 5 * MINUTE;

// ------------------------------------------------------------------------------------ Gemeinsamer Stand

export type CheckKind = 'check' | 'resync';

/** Eine Prüfung aus diesem Fenster. Sie läuft weiter, wenn der Nutzer die Ansicht verlässt. */
export interface Check {
  /** `null`: zu Ende. */
  doing: CheckKind | null;
  /** Warum es kein Ergebnis gibt. */
  error: unknown;
  /** Nummer des Ergebnisses, das bei einem Fehler schon da war: Ein anderes überholt den Fehler. */
  before: number | null;
}

export interface SyncState {
  /** `undefined`: noch nicht gelesen. `null`: hier gibt es keinen Sync (Browser). */
  status: SyncStatus | null | undefined;
  /** Der Zustand ließ sich nicht lesen; `status` ist der letzte bekannte. */
  failure: string | null;
  /** Je Gerätekennung. */
  checks: Readonly<Record<string, Check>>;
}

interface Shared {
  subscribe: (listener: () => void) => () => void;
  get: () => SyncState;
  adopt: (status: SyncStatus | null) => void;
  load: () => Promise<void>;
  /** Prüft; Fortschritt und Fehler stehen in `checks`, das Ergebnis im Zustand (`lastCheck`). */
  check: (deviceId: string, what: CheckKind) => Promise<void>;
}

function createShared(api: WeileApi): Shared {
  let state: SyncState = { status: undefined, failure: null, checks: {} };
  let asked = 0;
  let off: (() => void)[] = [];
  const listeners = new Set<() => void>();
  // Wann hier eine Verbindung abriss. `lastSeen` ist der Beginn der Sitzung oder der letzte Abgleich;
  // nach Stunden ohne Änderung hieße es sonst sofort „nicht erreichbar seit 3 Std.“.
  const lost = new Map<string, number>();

  /** Was hier geprüft wurde, falls der Zustand es noch nicht nennt. */
  const reports = new Map<string, SyncCheckReport>();
  const withReport = (p: SyncPeerView): SyncPeerView => {
    const own = reports.get(p.deviceId);
    return own && (p.lastCheck?.number ?? -1) < own.number ? { ...p, lastCheck: own } : p;
  };

  const set = (next: SyncState) => {
    state = next;
    listeners.forEach((l) => l());
  };
  const adopt = (status: SyncStatus | null) => {
    asked++; // was noch unterwegs ist, ist älter
    const before = state.status?.peers ?? [];
    // Ein entferntes Gerät kann mit derselben Kennung wiederkommen; Altes gilt dann nicht mehr.
    const known = new Set(status?.peers.map((p) => p.deviceId));
    for (const kept of [reports, lost]) for (const id of kept.keys()) if (!known.has(id)) kept.delete(id);
    const checks = Object.fromEntries(Object.entries(state.checks).filter(([id]) => known.has(id)));
    const peers = status?.peers.map(withReport).map((p) => {
      if (!p.connected && before.some((b) => b.deviceId === p.deviceId && b.connected)) lost.set(p.deviceId, Date.now());
      const at = p.connected ? undefined : lost.get(p.deviceId);
      return at === undefined ? p : { ...p, lastSeen: Math.max(p.lastSeen ?? 0, at) };
    });
    set({ ...state, checks, status: status && { ...status, peers: peers! }, failure: null });
  };
  const load = async () => {
    const mine = ++asked;
    try {
      const status = await api.syncStatus();
      if (mine === asked) adopt(status);
    } catch (e) {
      if (mine === asked) set({ ...state, failure: errorText(e) });
    }
  };
  const check = async (deviceId: string, what: CheckKind) => {
    const last = () => state.status?.peers.find((p) => p.deviceId === deviceId)?.lastCheck?.number ?? null;
    const note = (c: Check) => set({ ...state, checks: { ...state.checks, [deviceId]: c } });
    note({ doing: what, error: null, before: null });
    try {
      reports.set(deviceId, await (what === 'check' ? api.syncCheck(deviceId) : api.syncResync(deviceId)));
      if (state.status) state = { ...state, status: { ...state.status, peers: state.status.peers.map(withReport) } };
      note({ doing: null, error: null, before: null });
    } catch (error) {
      note({ doing: null, error, before: last() });
    }
    void load();
  };
  return {
    get: () => state,
    check,
    adopt,
    load,
    subscribe: (listener) => {
      listeners.add(listener);
      if (listeners.size === 1) {
        off = [
          api.onSyncChanged(() => void load()),
          api.onSyncPairing(() => void load()),
          // Kommt bis zu zehnmal in der Sekunde: ohne den Zustand jedes Mal neu zu lesen.
          api.onSyncJoinProgress((joining) => state.status && set({ ...state, status: { ...state.status, joining } })),
        ];
        void load();
      }
      return () => {
        listeners.delete(listener);
        if (listeners.size === 0) off.forEach((f) => f());
      };
    },
  };
}

const shared = new WeakMap<WeileApi, Shared>();
const nobody = () => () => {};

/**
 * Zustand des Abgleichs, der den Ereignissen folgt; alle Stellen teilen sich einen. `adopt` übernimmt,
 * was ein Befehl zurückgibt, `load` liest neu. Lesen darf ihn nur das Hauptfenster: Im Notizfenster bleibt er `undefined`.
 */
export function useSync(api: WeileApi, inNoteWindow = false): SyncState & Pick<Shared, 'adopt' | 'load' | 'check'> {
  let s = shared.get(api);
  if (!s) shared.set(api, (s = createShared(api)));
  const state = useSyncExternalStore(inNoteWindow ? nobody : s.subscribe, s.get);
  return { ...state, adopt: s.adopt, load: s.load, check: s.check };
}

/** Liest den Zustand neu, wenn ihn hier jemand zeigt (ein Notizfenster nicht). */
export function reloadSync(api: WeileApi): void {
  const s = shared.get(api);
  if (s?.get().status !== undefined) void s?.load();
}

// ------------------------------------------------------------------------------------------------ Fehler

export function errorText(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

/** Art eines Fehlers der Sync-Befehle (`ApiError`). */
export function errorKind(e: unknown): SyncFailureKind | null {
  return typeof e === 'object' && e !== null && 'kind' in e ? (e.kind as SyncFailureKind) : null;
}

// ------------------------------------------------------------------------------------------------ Worte

/** Zahl mit Tausenderpunkt. */
export const count = (n: number) => n.toLocaleString(dateLocale());

/** Dauer nach „vor“ und „seit“: „2 Min.“, „3 Std.“, „4 Tagen“. */
function duration(ms: number): string {
  if (ms < HOUR) return t('{n} Min.', { n: Math.max(1, Math.floor(ms / MINUTE)) });
  if (ms < DAY) return t('{n} Std.', { n: Math.floor(ms / HOUR) });
  return tn(Math.floor(ms / DAY), '{n} Tag', '{n} Tagen');
}

/** „gerade eben“, „vor 2 Min.“ */
export function ago(at: number, now: number): string {
  return now - at < MINUTE ? t('gerade eben') : t('vor {d}', { d: duration(now - at) });
}

/** Wofür das Zeichen steht; die Worte dazu liefert `syncLine`. */
export type SyncKind = 'off' | 'busy' | 'waiting' | 'synced' | 'syncing' | 'unreachable' | 'paused' | 'action';

export interface SyncLine {
  kind: SyncKind;
  text: string;
  /** Ohne Zeitangabe, zum Vorlesen bei einer Änderung. */
  plain: string;
}

const same = (kind: SyncKind, text: string): SyncLine => ({ kind, text, plain: text });

/**
 * Was der Nutzer selbst beheben muss; sonst `null`. Es zählt `problem`: Der Text in `paused` kommt bei
 * verschiedenen Versionen ebenso wie bei einer älteren Kopie und bleibt bis zur nächsten Sitzung stehen,
 * auch wenn das Gerät inzwischen nur aus ist.
 */
function peerTrouble(p: SyncPeerView): string | null {
  const name = { name: p.name };
  // Während einer Sitzung gibt es nur diese Art (Anhang beschädigt, Eintrag zu groß).
  if (p.connected) return p.problem === 'other' ? t('Mit {name} verbunden, aber etwas ließ sich nicht übertragen', name) : null;
  switch (p.problem) {
    case 'refused_there':
      return t('Dieses Gerät ist auf {name} nicht mehr eingetragen', name);
    case 'device_id_changed':
      return t('{name} muss neu verbunden werden', name);
    case 'paused':
      return t('Abgleich mit {name} ruht: verschiedene Weile-Versionen', name);
    case 'behind_own_history':
      return t('Abgleich mit {name} ruht: ältere Kopie der Bibliothek', name);
    case 'other':
      return t('Abgleich mit {name} ist gestört', name);
    case 'unreachable':
      return null;
    case null:
      return p.paused ? t('Abgleich mit {name} ruht', name) : null;
  }
}

/** Die letzte Prüfung fand Unterschiede; das gilt, bis eine spätere keine mehr findet. */
const uneven = (p: SyncPeerView) => (p.lastCheck?.equal === false ? t('{name} und dieses Gerät haben nicht denselben Inhalt', { name: p.name }) : null);

/** Nach der Begrüßung (`lastSeen`) ist der Abgleich erst fertig, wenn auch `lastSync` so weit ist. */
const syncing = (p: SyncPeerView) => p.connected && (p.lastSync === null || (p.lastSeen ?? 0) > p.lastSync);

/** Es holt noch Anhänge von hier; der Abgleich selbst ist vielleicht schon fertig. */
const sending = (p: SyncPeerView) => p.connected && p.sendingFiles;
const fetching = (p: SyncPeerView) => p.connected && p.fetchingFiles;

const contact = (p: SyncPeerView) => p.lastSeen ?? p.lastSync;

function startTrouble(s: SyncStatus): string {
  switch (s.problem!) {
    case 'keychain_unavailable':
      return t('Sync läuft nicht: kein Zugriff auf den Schlüsselbund');
    case 'key_missing':
      return t('Sync läuft nicht: Der Schlüssel dieses Geräts fehlt');
    case 'key_unusable':
      return t('Sync läuft nicht: Der Schlüssel dieses Geräts ist unbrauchbar');
    case 'port_in_use':
      return t('Sync läuft nicht: Port {port} ist belegt', { port: s.port });
    case 'no_device_id':
      return t('Sync läuft nicht: Dateien von Weile sind nicht lesbar');
    case 'no_library_id':
      return t('Sync läuft nicht: Weile muss neu starten');
    case 'other':
      return t('Sync läuft nicht');
  }
}

/** Der Zustand in einer Zeile. Was ein Eingreifen braucht, geht vor. */
export function syncLine(s: SyncStatus, now: number): SyncLine {
  if (s.busy) return same('busy', t('Weile verbindet oder trennt gerade Geräte oder wechselt die Bibliothek …'));
  if (s.problem) return same('action', startTrouble(s));
  if (!s.enabled) return same('off', t('Sync ist aus'));
  if (s.paused) return same('paused', t('Sync ist pausiert'));
  if (s.removedHere) return same('action', t('Dieses Gerät wurde aus dem Verbund entfernt'));
  if (!s.running) return same('busy', t('Sync startet …'));
  if (!s.peers.length) return same('waiting', t('Wartet auf ein anderes Gerät'));

  const trouble = [...s.peers.map(peerTrouble), ...s.peers.map(uneven)].find((text) => text !== null);
  if (trouble) return same('action', trouble);
  const names = (peers: SyncPeerView[]) => ({ name: peers.length > 2 ? t('{n} Geräten', { n: peers.length }) : peers.map((p) => p.name).join(', ') });
  const busy = s.peers.filter(syncing);
  if (busy.length) return same('syncing', t('Gleicht mit {name} ab …', names(busy)));
  const from = s.peers.filter(fetching);
  if (from.length) return same('syncing', t('Lädt Anhänge von {name} …', names(from)));
  const to = s.peers.filter(sending);
  if (to.length) return same('syncing', t('Überträgt Anhänge an {name} …', names(to)));
  const here = s.peers.filter((p) => p.connected);
  if (here.length) {
    const plain = t('Abgeglichen mit {name}', names(here));
    // Bei mehreren gilt der älteste Stand.
    const at = Math.min(...here.map((p) => p.lastSync!));
    return { kind: 'synced', plain, text: `${plain} · ${ago(at, now)}` };
  }
  if (s.peers.length > 1) return same('unreachable', t('Kein Gerät erreichbar'));
  return away(s.peers[0], now, true);
}

/** Zeile eines Geräts, das nicht verbunden ist. */
function away(p: SyncPeerView, now: number, named: boolean): SyncLine {
  const [at, name] = [contact(p), { name: p.name }];
  const plain = named ? t('{name} nicht erreichbar', name) : t('Nicht erreichbar');
  // Ohne `problem` gab es seit dem Start noch keinen Versuch, etwa weil es sich noch nicht gemeldet hat.
  if (p.problem === null && at !== null) {
    const looking = named ? t('Sucht {name} …', name) : t('Wird gesucht …');
    return { kind: 'unreachable', plain: looking, text: `${looking} ${t('Zuletzt verbunden {ago}', { ago: ago(at, now) })}` };
  }
  if (at === null || now - at < MINUTE) return same('unreachable', plain);
  return { kind: 'unreachable', plain, text: `${plain} ${t('seit {d}', { d: duration(now - at) })}` };
}

/** Der Stand eines Geräts in seiner Karte. */
export function peerLine(p: SyncPeerView, s: SyncStatus, now: number): SyncLine {
  const trouble = peerTrouble(p);
  if (trouble) return same('action', trouble);
  if (!s.running) {
    const text = p.lastSync === null ? t('Noch nicht abgeglichen') : t('Zuletzt abgeglichen {ago}', { ago: ago(p.lastSync, now) });
    return same(s.paused ? 'paused' : 'off', text);
  }
  const differs = uneven(p);
  if (differs) return same('action', differs);
  if (syncing(p)) return same('syncing', t('Gleicht ab …'));
  if (fetching(p)) return same('syncing', t('Lädt Anhänge …'));
  if (sending(p)) return same('syncing', t('Überträgt Anhänge …'));
  if (p.connected) return { kind: 'synced', plain: t('Abgeglichen'), text: `${t('Abgeglichen')} · ${ago(p.lastSync!, now)}` };
  return away(p, now, false);
}
