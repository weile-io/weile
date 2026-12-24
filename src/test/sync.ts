import type { SyncCheckReport, SyncPeerView, SyncStatus, WeileApi } from '../api/types';

/** Gekoppeltes, verbundenes und abgeglichenes Gerät. */
export const peer = (over: Partial<SyncPeerView> = {}): SyncPeerView => ({
  deviceId: 'dev-mac',
  name: 'Mac',
  connected: true,
  sendingFiles: false,
  fetchingFiles: false,
  lastSync: null,
  lastSeen: over.lastSync ?? null,
  paused: null,
  lastError: '',
  problem: null,
  clockSkewMs: null,
  openConflicts: 0,
  openQuestions: 0,
  rejectedAttempts: 0,
  checking: false,
  lastCheck: null,
  ...over,
});

/** Ergebnis einer Prüfung ohne Abweichungen. */
export const report = (over: Partial<SyncCheckReport> = {}): SyncCheckReport => ({
  number: 1,
  equal: true,
  documents: 1234,
  people: 56,
  attachments: 789,
  repaired: 0,
  differing: 0,
  titles: [],
  checkedAt: 0,
  advice: null,
  ...over,
});

/** Eingeschalteter Sync ohne Geräte. */
export const syncStatus = (over: Partial<SyncStatus> = {}): SyncStatus => ({
  available: true,
  enabled: true,
  paused: false,
  running: true,
  port: 47332,
  defaultPort: 47332,
  name: 'Büro-PC',
  error: null,
  problem: null,
  discoveryError: null,
  removedHere: false,
  rejectedAttempts: 0,
  pairingUntil: null,
  pairing: null,
  joining: null,
  busy: false,
  generation: 1,
  addresses: ['192.168.1.5'],
  peers: [],
  found: [],
  openConflicts: 0,
  openQuestions: 0,
  documents: 12,
  ...over,
});

export const syncOff = (over: Partial<SyncStatus> = {}) => syncStatus({ enabled: false, running: false, ...over });

/** Fehler eines Sync-Befehls, wie `ApiError` in tauri.ts. */
export const syncError = (kind: string, message: string) => Object.assign(new Error(message), { kind, stillPaired: null, peer: null });

/** Befehle zum Abgleich, die auch ein Notizfenster aufrufen darf (src-tauri/src/sync/commands.rs). */
const EVERYWHERE = ['syncConflicts', 'syncResolveConflict', 'syncQuestions', 'syncAnswerQuestion', 'syncAdoptedFrom'];

/** `api`, wie ein Notizfenster sie hat: Alle anderen Befehle zum Abgleich scheitern dort. */
export function noteWindowApi<T extends WeileApi>(api: T): T {
  const only = () => Promise.reject(syncError('other', 'Nur im Hauptfenster möglich'));
  const names = Object.keys(api).filter((k) => k.startsWith('sync') && !EVERYWHERE.includes(k));
  return Object.assign(Object.create(api) as T, Object.fromEntries(names.map((k) => [k, only])));
}
