import { act, render, screen, waitFor } from '@testing-library/react';
import { createMemoryApi } from '../api/memory';
import type { SyncPeerProblem, SyncStartProblem, SyncStatus } from '../api/types';
import { peer, report, syncOff, syncStatus } from '../test/sync';
import { syncLine, useSync } from './sync';
import { HOUR, MINUTE } from './time';

const NOW = new Date(2026, 11, 22, 14, 0).getTime();
const line = (s: SyncStatus) => syncLine(s, NOW);
const synced = (over = {}) => peer({ lastSync: NOW - 2 * MINUTE, ...over });
const away = (over = {}) => peer({ connected: false, problem: 'unreachable', lastSync: NOW - 5 * HOUR, lastSeen: NOW - 3 * HOUR, ...over });

describe('Zustandszeile', () => {
  it.each<[string, SyncStatus, string, string]>([
    ['aus', syncOff(), 'off', 'Sync ist aus'],
    ['ohne Geräte', syncStatus(), 'waiting', 'Wartet auf ein anderes Gerät'],
    ['pausiert', syncStatus({ paused: true, running: false, peers: [away()] }), 'paused', 'Sync ist pausiert'],
    ['abgeglichen', syncStatus({ peers: [synced()] }), 'synced', 'Abgeglichen mit Mac · vor 2 Min.'],
    ['gerade eben', syncStatus({ peers: [synced({ lastSync: NOW - 5000 })] }), 'synced', 'Abgeglichen mit Mac · gerade eben'],
    ['erster Abgleich', syncStatus({ peers: [peer({ lastSeen: NOW })] }), 'syncing', 'Gleicht mit Mac ab …'],
    ['wieder verbunden, noch nicht fertig', syncStatus({ peers: [synced({ lastSeen: NOW })] }), 'syncing', 'Gleicht mit Mac ab …'],
    ['nicht erreichbar', syncStatus({ peers: [away()] }), 'unreachable', 'Mac nicht erreichbar seit 3 Std.'],
    ['nach dem Start noch nichts gehört', syncStatus({ peers: [away({ problem: null })] }), 'unreachable', 'Sucht Mac … Zuletzt verbunden vor 3 Std.'],
    ['nie verbunden', syncStatus({ peers: [away({ lastSeen: null, lastSync: null })] }), 'unreachable', 'Mac nicht erreichbar'],
    ['eins von zweien da', syncStatus({ peers: [synced(), away({ deviceId: 'x', name: 'iMac' })] }), 'synced', 'Abgeglichen mit Mac · vor 2 Min.'],
    ['keins von zweien da', syncStatus({ peers: [away(), away({ deviceId: 'x', name: 'iMac' })] }), 'unreachable', 'Kein Gerät erreichbar'],
    ['drüben entfernt', syncStatus({ peers: [synced(), away({ deviceId: 'x', name: 'iMac', problem: 'refused_there' })] }), 'action', 'Dieses Gerät ist auf iMac nicht mehr eingetragen'],
    ['hier entfernt', syncStatus({ removedHere: true }), 'action', 'Dieses Gerät wurde aus dem Verbund entfernt'],
    ['Start scheitert', syncStatus({ running: false, problem: 'keychain_unavailable', error: 'x' }), 'action', 'Sync läuft nicht: kein Zugriff auf den Schlüsselbund'],
    ['Einschalten scheitert', syncOff({ problem: 'keychain_unavailable', error: 'x' }), 'action', 'Sync läuft nicht: kein Zugriff auf den Schlüsselbund'],
    ['startet', syncStatus({ running: false }), 'busy', 'Sync startet …'],
    ['Beitritt', syncStatus({ busy: true, running: false }), 'busy', 'Weile verbindet oder trennt gerade Geräte oder wechselt die Bibliothek …'],
    ['drei Geräte da', syncStatus({ peers: ['a', 'b', 'c'].map((id) => synced({ deviceId: id, name: id })) }), 'synced', 'Abgeglichen mit 3 Geräten · vor 2 Min.'],
    ['zwei Geräte da', syncStatus({ peers: ['a', 'b'].map((id) => synced({ deviceId: id, name: id })) }), 'synced', 'Abgeglichen mit a, b · vor 2 Min.'],
    // Der Kern setzt `paused` bei beiden Arten der Pause; was es ist, sagt nur `problem`.
    ['ältere Kopie', syncStatus({ peers: [away({ problem: 'behind_own_history', paused: 'Bitte neu beitreten', lastError: 'x' })] }), 'action', 'Abgleich mit Mac ruht: ältere Kopie der Bibliothek'],
    ['verschiedene Versionen', syncStatus({ peers: [away({ problem: 'paused', paused: 'Bitte aktualisieren', lastError: 'x' })] }), 'action', 'Abgleich mit Mac ruht: verschiedene Weile-Versionen'],
    // `paused` bleibt bis zur nächsten Sitzung stehen, auch wenn das Gerät danach weg ist.
    ['Pause, dann weg', syncStatus({ peers: [away({ paused: 'Bitte aktualisieren' })] }), 'unreachable', 'Mac nicht erreichbar seit 3 Std.'],
    ['Pause, dann entfernt', syncStatus({ peers: [away({ problem: 'refused_there', paused: 'Bitte aktualisieren' })] }), 'action', 'Dieses Gerät ist auf Mac nicht mehr eingetragen'],
    ['Pause, Grund noch nicht gemeldet', syncStatus({ peers: [away({ problem: null, paused: 'Bitte aktualisieren' })] }), 'action', 'Abgleich mit Mac ruht'],
    ['verbunden mit Fehler', syncStatus({ peers: [synced({ problem: 'other', lastError: 'x' })] }), 'action', 'Mit Mac verbunden, aber etwas ließ sich nicht übertragen'],
    ['Prüfung fand Unterschiede', syncStatus({ peers: [synced({ lastCheck: report({ equal: false, differing: 3 }) })] }), 'action', 'Mac und dieses Gerät haben nicht denselben Inhalt'],
    ['holt noch Anhänge von hier', syncStatus({ peers: [synced({ sendingFiles: true })] }), 'syncing', 'Überträgt Anhänge an Mac …'],
    ['Anhänge an eines von zweien', syncStatus({ peers: [synced({ sendingFiles: true }), synced({ deviceId: 'x', name: 'iMac' })] }), 'syncing', 'Überträgt Anhänge an Mac …'],
    ['holt selbst Anhänge', syncStatus({ peers: [synced({ fetchingFiles: true })] }), 'syncing', 'Lädt Anhänge von Mac …'],
    ['Anhänge, Verbindung weg', syncStatus({ peers: [away({ sendingFiles: true })] }), 'unreachable', 'Mac nicht erreichbar seit 3 Std.'],
    ['danach wieder gleich', syncStatus({ peers: [synced({ lastCheck: report() })] }), 'synced', 'Abgeglichen mit Mac · vor 2 Min.'],
  ])('%s', (_name, status, kind, text) => {
    expect(line(status)).toMatchObject({ kind, text });
  });

  it('jede Störung hat einen eigenen Text', () => {
    const starts: SyncStartProblem[] = ['keychain_unavailable', 'key_missing', 'key_unusable', 'port_in_use', 'no_device_id', 'no_library_id', 'other'];
    const peers: SyncPeerProblem[] = ['refused_there', 'device_id_changed', 'paused', 'behind_own_history', 'other'];
    const texts = [
      ...starts.map((problem) => line(syncStatus({ running: false, problem, error: 'roh' }))),
      ...peers.map((problem) => line(syncStatus({ peers: [away({ problem, lastError: 'roh' })] }))),
    ];
    expect(new Set(texts.map((l) => l.text)).size).toBe(starts.length + peers.length);
    for (const l of texts) {
      expect(l.kind).toBe('action');
      expect(l.text).not.toContain('roh');
    }
  });

  it('die Fassung zum Vorlesen enthält keine Zeit', () => {
    expect(line(syncStatus({ peers: [synced()] })).plain).toBe('Abgeglichen mit Mac');
    expect(line(syncStatus({ peers: [away()] })).plain).toBe('Mac nicht erreichbar');
  });
});

describe('useSync', () => {
  afterEach(() => vi.useRealTimers());

  it('folgt den Ereignissen, für alle gemeinsam', async () => {
    const api = createMemoryApi(() => NOW);
    const read = vi.spyOn(api, 'syncStatus');
    const Name = () => <p>{useSync(api).status?.name ?? 'nichts'}</p>;
    render(
      <>
        <Name />
        <Name />
      </>,
    );
    expect(await screen.findAllByText('nichts')).toHaveLength(2);
    expect(read).toHaveBeenCalledOnce();
    await act(async () => api.putSync(syncStatus({ name: 'Laptop' })));
    expect(await screen.findAllByText('Laptop')).toHaveLength(2);
  });

  it('eine überholte Antwort gilt nicht', async () => {
    const api = createMemoryApi(() => NOW);
    let late: (s: SyncStatus) => void = () => {};
    api.syncStatus = vi
      .fn()
      .mockReturnValueOnce(new Promise((ok) => (late = ok)))
      .mockResolvedValue(syncStatus({ name: 'neu' }));
    const Name = () => <p>{useSync(api).status?.name ?? 'nichts'}</p>;
    render(<Name />);
    await act(async () => api.emit('sync-changed'));
    expect(await screen.findByText('neu')).toBeInTheDocument();
    await act(async () => late(syncStatus({ name: 'alt' })));
    expect(screen.getByText('neu')).toBeInTheDocument();
  });

  it('das neuere Ergebnis sagt die laufende Nummer, nicht die Uhr; ein entferntes Gerät nimmt seines mit', async () => {
    const api = createMemoryApi(() => NOW);
    const With = () => {
      const { status, checks, check } = useSync(api);
      const p = status?.peers[0];
      return (
        <button type="button" onClick={() => void check('dev-mac', 'check')}>
          {p ? `${p.lastCheck?.number ?? 'keins'} ${checks['dev-mac'] ? 'geprüft' : ''}` : 'leer'}
        </button>
      );
    };
    render(<With />);
    const shown = (text: string) => waitFor(() => expect(screen.getByRole('button')).toHaveTextContent(text));
    // Der Zustand nennt das Ergebnis noch nicht; die Uhr wurde inzwischen zurückgestellt.
    const old = syncStatus({ peers: [synced({ lastCheck: report({ number: 1, checkedAt: NOW + HOUR }) })] });
    await act(async () => api.putSync(old));
    api.syncCheck = async () => report({ number: 2, checkedAt: NOW });
    await act(async () => screen.getByRole('button').click());
    await shown('2 geprüft');
    await act(async () => api.putSync(syncStatus({ peers: [synced({ lastCheck: report({ number: 3, checkedAt: NOW - HOUR }) })] })));
    await shown('3 geprüft');
    await act(async () => api.putSync(syncStatus()));
    await shown('leer');
    await act(async () => api.putSync(syncStatus({ peers: [synced()] })));
    await shown('keins');
    expect(screen.getByRole('button')).not.toHaveTextContent('geprüft');
  });

  it('reißt die Verbindung ab, zählt „nicht erreichbar seit“ ab jetzt', async () => {
    vi.useFakeTimers({ now: NOW, toFake: ['Date'] });
    const api = createMemoryApi(() => NOW);
    const Line = () => {
      const { status } = useSync(api);
      return <p>{status ? syncLine(status, Date.now()).text : ''}</p>;
    };
    render(<Line />);
    // Seit 3 Stunden verbunden, ohne dass etwas zu übertragen war.
    await act(async () => api.putSync(syncStatus({ peers: [peer({ lastSync: NOW - 3 * HOUR })] })));
    await screen.findByText('Abgeglichen mit Mac · vor 3 Std.');
    await act(async () => api.putSync(syncStatus({ peers: [away({ lastSync: NOW - 3 * HOUR })] })));
    vi.setSystemTime(NOW + 5 * MINUTE);
    await act(async () => api.emit('sync-changed'));
    expect(await screen.findByText('Mac nicht erreichbar seit 5 Min.')).toBeInTheDocument();
  });
});
