// Zustand des Abgleichs für die Oberfläche: ein gemeinsamer Stand je API (`useSync`) und daraus eine
// Zeile in einfachen Worten (`syncLine`), für die Ansicht „Sync“, die Einstellungen und die Kopfzeile.

import { useSyncExternalStore } from 'react';
import type { SyncFailureKind, SyncPeerView, SyncStatus, WeileApi } from '../api/types';
import { dateLocale, t, tn } from '../i18n';
import { DAY, HOUR, MINUTE } from './time';

/** Ab so viel Unterschied stört eine falsch gehende Uhr das Zusammenführen. */
export const CLOCK_SKEW_MS = 5 * MINUTE;

// ------------------------------------------------------------------------------------ Gemeinsamer Stand

export interface SyncState {
  /** `undefined`: noch nicht gelesen. `null`: hier gibt es keinen Sync (Browser). */
  status: SyncStatus | null | undefined;
  /** Der Zustand ließ sich nicht lesen; `status` ist der letzte bekannte. */
  failure: string | null;
}

interface Shared {
  subscribe: (listener: () => void) => () => void;
  get: () => SyncState;
  adopt: (status: SyncStatus | null) => void;
  load: () => Promise<void>;
}

function createShared(api: WeileApi): Shared {
  let state: SyncState = { status: undefined, failure: null };
  let asked = 0;
  let off: (() => void)[] = [];
  const listeners = new Set<() => void>();
  // Wann hier eine Verbindung abriss. `lastSeen` ist der Beginn der Sitzung oder der letzte Abgleich;
  // nach Stunden ohne Änderung hieße es sonst sofort „nicht erreichbar seit 3 Std.“.
  const lost = new Map<string, number>();

  const set = (next: SyncState) => {
    state = next;
    listeners.forEach((l) => l());
  };
  const adopt = (status: SyncStatus | null) => {
    asked++; // was noch unterwegs ist, ist älter
    const before = state.status?.peers ?? [];
    const peers = status?.peers.map((p) => {
      if (!p.connected && before.some((b) => b.deviceId === p.deviceId && b.connected)) lost.set(p.deviceId, Date.now());
      const at = p.connected ? undefined : lost.get(p.deviceId);
      return at === undefined ? p : { ...p, lastSeen: Math.max(p.lastSeen ?? 0, at) };
    });
    set({ status: status && { ...status, peers: peers! }, failure: null });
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
  return {
    get: () => state,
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

/**
 * Zustand des Abgleichs, der den Ereignissen folgt; alle Stellen teilen sich einen. `adopt` übernimmt,
 * was ein Befehl zurückgibt, `load` liest neu.
 */
export function useSync(api: WeileApi): SyncState & Pick<Shared, 'adopt' | 'load'> {
  let s = shared.get(api);
  if (!s) shared.set(api, (s = createShared(api)));
  const state = useSyncExternalStore(s.subscribe, s.get);
  return { ...state, adopt: s.adopt, load: s.load };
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

/** Was der Nutzer selbst beheben muss; sonst `null`. */
function peerTrouble(p: SyncPeerView): string | null {
  if (p.connected) return null;
  const name = { name: p.name };
  if (p.paused) return t('Abgleich mit {name} ruht: verschiedene Weile-Versionen', name);
  switch (p.problem) {
    case 'refused_there':
      return t('Dieses Gerät ist auf {name} nicht mehr eingetragen', name);
    case 'device_id_changed':
      return t('{name} muss neu verbunden werden', name);
    case 'paused':
      return t('Abgleich mit {name} ruht: verschiedene Weile-Versionen', name);
    case 'behind_own_history':
      return t('Abgleich mit {name} ruht: älterer Stand der Bibliothek', name);
    case 'other':
      return t('Abgleich mit {name} ist gestört', name);
    default:
      return null;
  }
}

/** Nach der Begrüßung (`lastSeen`) ist der Abgleich erst fertig, wenn auch `lastSync` so weit ist. */
const syncing = (p: SyncPeerView) => p.connected && (p.lastSync === null || (p.lastSeen ?? 0) > p.lastSync);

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

  const trouble = s.peers.map(peerTrouble).find((text) => text !== null);
  if (trouble) return same('action', trouble);
  const names = (peers: SyncPeerView[]) => ({ name: peers.map((p) => p.name).join(', ') });
  const busy = s.peers.filter(syncing);
  if (busy.length) return same('syncing', t('Gleicht mit {name} ab …', names(busy)));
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
  if (syncing(p)) return same('syncing', t('Gleicht ab …'));
  if (p.connected) return { kind: 'synced', plain: t('Abgeglichen'), text: `${t('Abgeglichen')} · ${ago(p.lastSync!, now)}` };
  return away(p, now, false);
}
