import type { SyncPeerView, SyncStatus } from '../api/types';

/** Gekoppeltes, verbundenes und abgeglichenes Gerät. */
export const peer = (over: Partial<SyncPeerView> = {}): SyncPeerView => ({
  deviceId: 'dev-mac',
  name: 'Mac',
  connected: true,
  lastSync: null,
  lastSeen: over.lastSync ?? null,
  paused: null,
  lastError: '',
  problem: null,
  clockSkewMs: null,
  openConflicts: 0,
  openQuestions: 0,
  rejectedAttempts: 0,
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
  peers: [],
  found: [],
  openConflicts: 0,
  openQuestions: 0,
  documents: 12,
  ...over,
});

export const syncOff = (over: Partial<SyncStatus> = {}) => syncStatus({ enabled: false, running: false, ...over });

/** Fehler eines Sync-Befehls, wie `ApiError` in tauri.ts. */
export const syncError = (kind: string, message: string) => Object.assign(new Error(message), { kind, stillPaired: null });
