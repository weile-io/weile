import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { createMemoryApi } from '../api/memory';
import type { SyncStatus } from '../api/types';
import { App } from '../App';
import { setLang } from '../i18n';
import { HOUR, MINUTE } from '../lib/time';
import { appMenu } from '../test/menu';
import { peer, syncError, syncOff, syncStatus } from '../test/sync';
import { SyncView } from './SyncView';

vi.mock('../editor/Editor', () => ({ Editor: () => <div data-testid="editor" /> }));

const NOW = new Date(2026, 11, 22, 14, 0).getTime();
const synced = (over = {}) => peer({ lastSync: NOW - 2 * MINUTE, ...over });
const away = (over = {}) => peer({ connected: false, problem: 'unreachable', lastSync: NOW - 5 * HOUR, lastSeen: NOW - 3 * HOUR, ...over });

async function show(status: SyncStatus | null, now = () => NOW) {
  const api = createMemoryApi(now);
  api.putSync(status);
  const onConnect = vi.fn();
  render(<SyncView api={api} now={now} onConnect={onConnect} />);
  await screen.findByRole('heading', { level: 1, name: 'Sync' });
  await waitFor(() => expect(document.querySelector('main')).not.toHaveAttribute('aria-busy', 'true'));
  return { api, onConnect };
}
const button = (name: string | RegExp) => screen.getByRole('button', { name });
const noButton = (name: string | RegExp) => expect(screen.queryByRole('button', { name })).toBeNull();
const click = async (name: string | RegExp) => {
  await act(async () => {
    fireEvent.click(button(name));
  });
};
const state = () => document.querySelector('.wl-sync__state')?.textContent;

afterEach(() => {
  vi.useRealTimers();
  setLang('de');
});

describe('Ansicht „Sync“', () => {
  it('im Browser nur ein Hinweis', async () => {
    await show(null);
    expect(screen.getByText('Sync gibt es nur in der Desktop-App.')).toBeInTheDocument();
    expect(screen.queryByRole('button')).toBeNull();
  });

  it('warnt immer, dass es eine Testversion ist', async () => {
    const { api } = await show(syncOff());
    const text =
      'Testversion: Bearbeite dieselbe Notiz nicht auf beiden Geräten gleichzeitig. Eine offene Notiz überschreibt sonst Änderungen vom anderen Gerät.';
    expect(screen.getByRole('note')).toHaveTextContent(text);
    await act(async () => api.putSync(syncStatus({ peers: [synced()] })));
    expect(screen.getByRole('note')).toHaveTextContent(text);
  });

  it('aus: erklärt die Systemabfragen und schaltet ein', async () => {
    const { api } = await show(syncOff());
    expect(state()).toBe('Sync ist aus');
    expect(screen.getByText(/lokale Netzwerk/)).toHaveTextContent('Firewall');
    noButton('Gerät hinzufügen');
    noButton(/verlassen/);
    await click('Sync einschalten');
    expect(api.calls).toEqual(['syncEnable']);
    expect(state()).toBe('Wartet auf ein anderes Gerät');
    expect(document.activeElement).toBe(screen.getByRole('heading', { level: 1 }));
  });

  it('an: Name, Pause, Gerät hinzufügen, Verbinden', async () => {
    const { api, onConnect } = await show(syncStatus({ peers: [synced()] }));
    const name = screen.getByLabelText('Name dieses Geräts');
    expect(name).toHaveValue('Büro-PC');
    fireEvent.change(name, { target: { value: 'Laptop' } });
    await click('Übernehmen');
    expect(name).toHaveValue('Laptop');
    await click('Mit einem Gerät verbinden …');
    expect(onConnect).toHaveBeenCalledWith();
    await act(async () => {
      fireEvent.click(screen.getByRole('checkbox', { name: 'Pausieren' }));
    });
    expect(api.calls).toEqual(['syncSetName:Laptop', 'syncSetPaused:true']);
    expect(state()).toBe('Sync ist pausiert');
    expect(screen.getByRole('checkbox', { name: 'Pausieren' })).toBeChecked();
    noButton('Gerät hinzufügen');
    expect(screen.getByRole('listitem')).toHaveTextContent('Zuletzt abgeglichen vor 2 Min.');
  });

  it('eine Eingabe bleibt stehen, wenn sich nebenbei etwas ändert', async () => {
    const { api } = await show(syncStatus());
    fireEvent.change(screen.getByLabelText('Name dieses Geräts'), { target: { value: 'Lap' } });
    await act(async () => api.putSync(syncStatus({ peers: [synced()] })));
    expect(screen.getByLabelText('Name dieses Geräts')).toHaveValue('Lap');
  });

  it('„Gerät hinzufügen“ zählt herunter und nennt, was drüben zu tun ist', async () => {
    vi.useFakeTimers({ now: NOW });
    const api = createMemoryApi(() => Date.now());
    api.putSync(syncStatus());
    await act(async () => {
      render(<SyncView api={api} now={() => Date.now()} />);
    });
    await click('Gerät hinzufügen');
    expect(api.calls).toEqual(['syncAllowPairing:true']);
    expect(screen.getByRole('timer')).toHaveTextContent('Bereit zum Koppeln, noch 5:00');
    await act(async () => vi.advanceTimersByTime(1000));
    expect(screen.getByRole('timer')).toHaveTextContent('noch 4:59');
    expect(screen.getByText(/„Büro-PC“ aussuchen/)).toHaveTextContent(':47332');
    await act(async () => vi.advanceTimersByTime(5 * MINUTE));
    expect(screen.queryByRole('timer')).toBeNull();
    expect(button('Gerät hinzufügen')).toBeInTheDocument();
  });

  it('nach 15 s ohne Fund erscheint die Prüfliste', async () => {
    vi.useFakeTimers({ now: NOW });
    const api = createMemoryApi(() => NOW);
    api.putSync(syncStatus());
    await act(async () => {
      render(<SyncView api={api} now={() => NOW} />);
    });
    await act(async () => vi.advanceTimersByTime(14_000));
    expect(screen.queryByText('Kein Gerät gefunden')).toBeNull();
    expect(screen.getByText('Sucht im Netz nach anderen Geräten …')).toBeInTheDocument();
    await act(async () => vi.advanceTimersByTime(1_500));
    const list = screen.getByRole('group', { name: 'Kein Gerät gefunden' });
    for (const text of ['im selben Netz', '„Gerät hinzufügen“', 'Lokales Netzwerk', 'Firewall', 'Adresse']) expect(list).toHaveTextContent(text);
    const found = [{ deviceId: 'x', name: 'Mac', sameLibrary: false, paired: false }];
    await act(async () => api.putSync(syncStatus({ found })));
    expect(screen.queryByText('Kein Gerät gefunden')).toBeNull();
    expect(screen.getByText(/Im Netz gefunden: Mac/)).toBeInTheDocument();
  });

  it('ohne Suche im Netz: Hinweis auf die Adresse von Hand', async () => {
    await show(syncStatus({ discoveryError: 'mDNS: socket' }));
    expect(screen.getByText(/finden sich hier nicht von selbst/)).toHaveTextContent('Adresse');
    expect(screen.getByText('mDNS: socket').closest('details')).not.toHaveAttribute('open');
    expect(screen.queryByText('Sucht im Netz nach anderen Geräten …')).toBeNull();
  });
});

describe('Geräte', () => {
  it('Stand je Gerät', async () => {
    await show(
      syncStatus({
        peers: [
          synced(),
          away({ deviceId: 'b', name: 'iMac' }),
          away({ deviceId: 'c', name: 'Alt', problem: 'paused', paused: 'Alt hat Weile 0.1, dieses Gerät 0.2. Bitte aktualisieren.' }),
        ],
      }),
    );
    const [mac, imac, alt] = screen.getAllByRole('listitem');
    expect(within(mac).getByRole('heading', { name: 'Mac' })).toBeInTheDocument();
    expect(mac).toHaveTextContent('Abgeglichen · vor 2 Min.');
    expect(imac).toHaveTextContent('Nicht erreichbar seit 3 Std.');
    expect(alt).toHaveTextContent('Alt hat Weile 0.1, dieses Gerät 0.2. Bitte aktualisieren.');
    expect(within(imac).getByRole('button', { name: 'Jetzt vollständig prüfen' })).toBeDisabled();
  });

  it('die Zeit läuft von selbst weiter', async () => {
    vi.useFakeTimers({ now: NOW });
    const api = createMemoryApi(() => Date.now());
    api.putSync(syncStatus({ peers: [synced()] }));
    await act(async () => {
      render(<SyncView api={api} now={() => Date.now()} />);
    });
    expect(state()).toBe('Abgeglichen mit Mac · vor 2 Min.');
    await act(async () => vi.advanceTimersByTime(3 * MINUTE));
    expect(state()).toBe('Abgeglichen mit Mac · vor 5 Min.');
    // Vorgelesen wird das nicht jede Minute.
    expect(document.querySelector('[role=status]')).toHaveTextContent('');
  });

  it('eine Änderung des Zustands wird vorgelesen', async () => {
    const { api } = await show(syncStatus({ peers: [synced()] }));
    await act(async () => api.putSync(syncStatus({ peers: [away()] })));
    expect(document.querySelector('[role=status]')).toHaveTextContent('Mac nicht erreichbar');
  });

  it('Uhrenhinweis erst ab 5 Minuten', async () => {
    const { api } = await show(syncStatus({ peers: [synced({ clockSkewMs: 4 * MINUTE })] }));
    expect(screen.queryByText(/Uhren/)).toBeNull();
    await act(async () => api.putSync(syncStatus({ peers: [synced({ clockSkewMs: -7 * MINUTE })] })));
    expect(screen.getByText(/Uhren/)).toHaveTextContent('7 Minuten');
  });

  it('drüben entfernt ist nicht ausgeschaltet, mit Weg zurück; der Rohtext steht nur in „Einzelheiten“', async () => {
    const p = away({ problem: 'refused_there', lastError: 'rejected: unknown_there' });
    const { onConnect } = await show(syncStatus({ peers: [p] }));
    const card = screen.getByRole('listitem');
    expect(card).toHaveTextContent('nicht nur ausgeschaltet');
    expect(within(card).getByText('rejected: unknown_there').closest('details')).not.toHaveAttribute('open');
    await click('Wieder verbinden …');
    expect(onConnect).toHaveBeenCalledWith(expect.objectContaining({ deviceId: 'dev-mac' }));
  });

  it('Entfernen fragt nach', async () => {
    const { api } = await show(syncStatus({ peers: [synced()] }));
    await click('Entfernen …');
    const ask = screen.getByRole('group', { name: 'Mac entfernen' });
    expect(ask).toHaveTextContent('gilt auf allen Geräten und ist endgültig');
    expect(document.activeElement).toBe(within(ask).getByRole('button', { name: 'Abbrechen' }));
    await click('Abbrechen');
    expect(document.activeElement).toBe(button('Entfernen …'));
    expect(api.calls).toEqual([]);
    await click('Entfernen …');
    await click('Ja, entfernen');
    expect(api.calls).toEqual(['syncRemovePeer:dev-mac']);
    expect(screen.queryByRole('listitem')).toBeNull();
    expect(document.activeElement).toBe(screen.getByRole('heading', { level: 1 }));
  });

  it('Esc schließt nur die Rückfrage', async () => {
    const outside = vi.fn();
    window.addEventListener('keydown', outside);
    await show(syncStatus({ peers: [synced()] }));
    await click('Entfernen …');
    fireEvent.keyDown(button('Abbrechen'), { key: 'Escape' });
    expect(screen.queryByRole('group', { name: 'Mac entfernen' })).toBeNull();
    expect(outside).not.toHaveBeenCalled();
    window.removeEventListener('keydown', outside);
  });

  it('nennt offene Konflikte und Löschfragen als Zahl', async () => {
    await show(syncStatus({ peers: [synced()], openConflicts: 3, openQuestions: 1 }));
    expect(screen.getByText(/3 Stellen wurden auf zwei Geräten geändert/)).toBeInTheDocument();
    expect(screen.getByText(/1 Löschung wartet/)).toBeInTheDocument();
  });
});

describe('Prüfen', () => {
  const report = { equal: true, documents: 1234, people: 56, attachments: 789, repaired: 0, differing: 0, checkedAt: new Date(2026, 11, 22, 14, 32).getTime() };

  it('alles gleich', async () => {
    const { api } = await show(syncStatus({ peers: [synced()] }));
    let done: (r: typeof report) => void = () => {};
    api.syncCheck = vi.fn(() => new Promise<typeof report>((ok) => (done = ok)));
    await click('Jetzt vollständig prüfen');
    expect(button('Wird geprüft …')).toBeDisabled();
    expect(button('Alles neu abgleichen')).toBeDisabled();
    await act(async () => done(report));
    expect(screen.getByText(/Alles gleich/)).toHaveTextContent('Alles gleich: 1.234 Notizen, 56 Personen, 789 Anhänge, geprüft um 14:32');
    expect(api.syncCheck).toHaveBeenCalledWith('dev-mac');
    noButton('Diagnose speichern …');
  });

  it('Abweichungen, mit Diagnose', async () => {
    const { api } = await show(syncStatus({ peers: [synced()] }));
    api.syncResync = vi.fn(async () => ({ ...report, equal: false, repaired: 2, differing: 3 }));
    await click('Alles neu abgleichen');
    const card = screen.getByRole('listitem');
    expect(card).toHaveTextContent('3 Einträge weichen noch ab');
    expect(card).toHaveTextContent('2 Abweichungen wurden behoben');
    api.syncSaveDiagnostic = vi.fn(async () => '/home/a/weile-sync-1.json');
    await click('Diagnose speichern …');
    expect(card).toHaveTextContent('Gespeichert: /home/a/weile-sync-1.json');
  });

  it('es wird noch geschrieben: eigener Text, kein Fehler', async () => {
    const { api } = await show(syncStatus({ peers: [synced()] }));
    api.syncCheck = vi.fn(async () => Promise.reject(syncError('still_editing', 'roh')));
    await click('Jetzt vollständig prüfen');
    expect(screen.getByText(/werden gerade Notizen bearbeitet/)).toBeInTheDocument();
    expect(screen.queryByRole('alert')).toBeNull();
  });

  it('andere Fehler als Text', async () => {
    const { api } = await show(syncStatus({ peers: [synced()] }));
    api.syncCheck = vi.fn(async () => Promise.reject(syncError('interrupted', 'Das wurde unterbrochen.')));
    await click('Jetzt vollständig prüfen');
    expect(screen.getByRole('alert')).toHaveTextContent('Das wurde unterbrochen.');
  });
});

describe('Störungen beim Start', () => {
  const broken = (over: Partial<SyncStatus>) => syncStatus({ running: false, error: 'Rohtext', ...over });

  it('Schlüsselbund: erneut versuchen', async () => {
    const { api } = await show(broken({ problem: 'keychain_unavailable' }));
    expect(screen.getByText(/Schlüsselbund entsperren/)).toBeInTheDocument();
    expect(screen.getByText('Rohtext').closest('details')).not.toHaveAttribute('open');
    await click('Erneut versuchen');
    expect(api.calls).toEqual(['syncRetry']);
  });

  it('klappt es wieder nicht, sagt die Ansicht das', async () => {
    const { api } = await show(broken({ problem: 'keychain_unavailable' }));
    api.syncRetry = vi.fn(async () => broken({ problem: 'keychain_unavailable' }));
    await click('Erneut versuchen');
    expect(screen.getByRole('alert')).toHaveTextContent('Es hat noch nicht geklappt.');
    expect(button('Erneut versuchen')).toBeEnabled();
  });

  it('nach gescheitertem Einschalten wird wieder eingeschaltet; der Fehler steht nur einmal da', async () => {
    const { api } = await show(syncOff());
    api.syncEnable = vi.fn(async () => {
      api.putSync(syncOff({ problem: 'keychain_unavailable', error: 'Rohtext' }));
      throw syncError('keychain_unavailable', 'Rohtext');
    });
    await click('Sync einschalten');
    noButton('Sync einschalten');
    expect(screen.queryByRole('alert')).toBeNull();
    await click('Erneut versuchen');
    expect(screen.getByRole('alert')).toHaveTextContent('Es hat noch nicht geklappt.');
    expect(api.syncEnable).toHaveBeenCalledTimes(2);
    expect(api.calls).toEqual([]);
  });

  it('belegter Port: anderen wählen', async () => {
    const { api } = await show(broken({ problem: 'port_in_use' }));
    expect(state()).toContain('Port 47332 ist belegt');
    fireEvent.change(screen.getByLabelText('Port'), { target: { value: '80' } });
    await click('Port übernehmen');
    expect(screen.getByRole('alert')).toHaveTextContent('zwischen 1024 und 65535');
    fireEvent.change(screen.getByLabelText('Port'), { target: { value: '47400' } });
    await click('Port übernehmen');
    expect(api.calls).toEqual(['syncSetPort:47400']);
  });

  it.each([
    ['Schlüssel fehlt', broken({ problem: 'key_missing', peers: [away()] })],
    ['Schlüssel unbrauchbar', broken({ problem: 'key_unusable' })],
    ['hier entfernt', syncStatus({ removedHere: true })],
  ])('%s: neuer Schlüssel nach Rückfrage', async (_name, status) => {
    const { api } = await show(status);
    const [first] = screen.getAllByRole('button', { name: 'Neuen Schlüssel erzeugen …' });
    fireEvent.click(first);
    const ask = screen.getByRole('group', { name: 'Neuen Schlüssel erzeugen' });
    expect(ask).toHaveTextContent('Deine Notizen bleiben');
    expect(ask).toHaveTextContent('neu gekoppelt');
    expect(ask).toHaveTextContent('den alten Eintrag');
    expect(api.calls).toEqual([]);
    await click('Ja, neuen Schlüssel erzeugen');
    expect(api.calls).toEqual(['syncNewKey']);
    expect(screen.getByText(/Der neue Schlüssel ist da/)).toBeInTheDocument();
  });

  it.each(['no_device_id', 'no_library_id', 'other'] as const)('%s hat Text und Einzelheiten', async (problem) => {
    await show(broken({ problem }));
    const box = screen.getByRole('group', { name: 'Störung' });
    expect(box.querySelector('p')?.textContent?.length).toBeGreaterThan(40);
    expect(within(box).getByText('Rohtext').closest('details')).not.toHaveAttribute('open');
  });
});

describe('Verlassen', () => {
  it('fragt nach und nennt, wen es nicht erreicht hat', async () => {
    const { api } = await show(syncStatus({ peers: [synced(), away({ deviceId: 'b', name: 'iMac' })] }));
    await click('Verbund verlassen …');
    const ask = screen.getByRole('group', { name: 'Verbund verlassen' });
    expect(ask).toHaveTextContent('Notizen bleiben auf diesem Gerät');
    expect(ask).toHaveTextContent('noch nicht abgeglichen');
    expect(ask).toHaveTextContent('neu beitreten');
    api.syncLeave = vi.fn(async () => {
      api.putSync(syncOff());
      return ['iMac'];
    });
    await click('Ja, verlassen');
    expect(screen.getByText(/iMac war nicht zu erreichen/)).toHaveTextContent('dort von Hand entfernen');
    expect(state()).toBe('Sync ist aus');
    expect(document.activeElement).toBe(screen.getByRole('heading', { level: 1 }));
  });

  it('scheitert es, steht der Fehler da und der Fokus auf dem Knopf', async () => {
    const { api } = await show(syncStatus({ peers: [synced()] }));
    api.syncLeave = vi.fn(async () => Promise.reject(syncError('busy', 'Bitte warten')));
    await click('Verbund verlassen …');
    await click('Ja, verlassen');
    expect(screen.getByRole('alert')).toHaveTextContent('Bitte warten');
    expect(document.activeElement).toBe(button('Verbund verlassen …'));
  });
});

describe('Wege zur Ansicht', () => {
  it('Menü, Befehlspalette und Einstellungen', async () => {
    const api = createMemoryApi(() => NOW);
    api.putSync(syncStatus({ peers: [synced()] }));
    render(<App api={api} now={() => NOW} />);
    await waitFor(() => expect(api.calls).toBeDefined());
    await appMenu('Sync');
    expect(await screen.findByRole('heading', { level: 1, name: 'Sync' })).toBeInTheDocument();
    expect(within(screen.getByRole('navigation')).getByText('Sync')).toHaveAttribute('aria-current', 'page');

    await appMenu(/Einstellungen/);
    const group = await screen.findByRole('region', { name: 'Sync' });
    expect(group).toHaveTextContent('Abgeglichen mit Mac · vor 2 Min.');
    fireEvent.click(within(group).getByRole('button', { name: 'Sync öffnen …' }));
    expect(await screen.findByRole('heading', { level: 1, name: 'Sync' })).toBeInTheDocument();

    fireEvent.keyDown(window, { key: 'k', ctrlKey: true });
    expect(await screen.findByRole('option', { name: /Sync öffnen/ })).toBeInTheDocument();
  });

  it('nicht vorhanden: kein Menüpunkt, keine Gruppe', async () => {
    const api = createMemoryApi(() => NOW);
    api.putSync(syncStatus({ available: false }));
    render(<App api={api} now={() => NOW} />);
    fireEvent.click(await screen.findByRole('button', { name: 'Weitere Aktionen' }));
    expect(screen.queryByRole('menuitem', { name: 'Sync' })).toBeNull();
    fireEvent.click(screen.getByRole('menuitem', { name: /Einstellungen/ }));
    await screen.findByRole('heading', { level: 1, name: 'Einstellungen' });
    expect(screen.queryByRole('region', { name: 'Sync' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Sync öffnen …' })).toBeNull();
  });
});

it('auf Englisch', async () => {
  setLang('en', 'en-US');
  const api = createMemoryApi(() => NOW);
  api.putSync(syncStatus({ peers: [away()] }));
  render(<SyncView api={api} now={() => NOW} />);
  await screen.findByRole('heading', { name: 'Devices' });
  expect(state()).toBe('Mac not reachable for 3 hr');
});
