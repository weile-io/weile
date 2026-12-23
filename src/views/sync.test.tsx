import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { createMemoryApi } from '../api/memory';
import type { SyncStatus } from '../api/types';
import { App } from '../App';
import { setLang } from '../i18n';
import { HOUR, MINUTE } from '../lib/time';
import { personClash } from '../test/conflicts';
import { appMenu } from '../test/menu';
import { peer, report, syncError, syncOff, syncStatus } from '../test/sync';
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
    expect(document.querySelectorAll('[role=status]')).toHaveLength(1);
    noButton('Gerät hinzufügen');
    noButton(/verlassen|ausschalten/);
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
    const ready = screen.getByText(/„Büro-PC“ aussuchen/);
    // Der Port ist die Vorgabe und steht deshalb nicht dabei.
    expect(ready).toHaveTextContent('die Adresse 192.168.1.5 ein');
    expect(ready).not.toHaveTextContent('47332');
  });

  it('ist die Zeit zum Koppeln um, wechselt der Knopf sofort', async () => {
    vi.useFakeTimers({ now: NOW });
    const api = createMemoryApi(() => Date.now());
    api.putSync(syncStatus({ pairingUntil: NOW + 10_000 }));
    await act(async () => {
      render(<SyncView api={api} now={() => Date.now()} />);
    });
    expect(button('Nicht mehr annehmen')).toBeInTheDocument();
    await act(async () => vi.advanceTimersByTime(10_100));
    expect(screen.queryByRole('timer')).toBeNull();
    expect(button('Gerät hinzufügen')).toBeInTheDocument();
  });

  it('eigene Adresse: mit anderem Port, mit mehreren, ohne', async () => {
    const pairingUntil = NOW + MINUTE;
    const { api } = await show(syncStatus({ pairingUntil, port: 47400, addresses: ['192.168.1.5', '10.8.0.2'] }));
    expect(screen.getByText(/aussuchen/)).toHaveTextContent('die Adresse 192.168.1.5:47400 ein (oder 10.8.0.2:47400)');
    await act(async () => api.putSync(syncStatus({ pairingUntil, addresses: [] })));
    expect(screen.getByText(/aussuchen/)).toHaveTextContent('Netzwerkeinstellungen');
  });

  it('die Adresse folgt einem Netzwechsel', async () => {
    vi.useFakeTimers({ now: NOW });
    const api = createMemoryApi(() => Date.now());
    api.putSync(syncStatus({ pairingUntil: NOW + 5 * MINUTE }));
    await act(async () => {
      render(<SyncView api={api} now={() => Date.now()} />);
    });
    api.syncStatus = async () => syncStatus({ pairingUntil: NOW + 5 * MINUTE, addresses: ['10.0.0.7'] });
    await act(async () => vi.advanceTimersByTime(10_000));
    expect(screen.getByText(/aussuchen/)).toHaveTextContent('10.0.0.7');
  });

  it('sagt vor dem Klick, wessen Notizen bleiben', async () => {
    const { api } = await show(syncStatus());
    const both = () => screen.getByText(/dessen Notizen bleiben sollen/);
    expect(both()).toHaveTextContent('„Mit einem Gerät verbinden …“');
    expect(both()).toHaveTextContent('werden beim ersten Verbinden ersetzt');
    expect(both()).toHaveTextContent('Sicherung');
    await act(async () => api.putSync(syncStatus({ pairingUntil: NOW + MINUTE })));
    // Der Knopf heißt jetzt anders.
    noButton('Gerät hinzufügen');
    expect(screen.queryByText(/dessen Notizen bleiben sollen/, { selector: 'p' })).toBeNull();
    await act(async () => api.putSync(syncStatus({ running: false })));
    expect(screen.queryByText(/dessen Notizen bleiben sollen/, { selector: 'p' })).toBeNull();
  });

  it('ist ein Gerät gekoppelt, steht der Hinweis hinter „Weiteres Gerät“', async () => {
    await show(syncStatus({ peers: [synced()] }));
    const more = screen.getByText('Weiteres Gerät').closest('details')!;
    expect(more).not.toHaveAttribute('open');
    expect(more).toHaveTextContent('Dessen Notizen werden beim ersten Verbinden ersetzt');
  });

  it('Reihenfolge: Geräte, dieses Gerät, Erweitert, Verlassen', async () => {
    await show(syncStatus({ peers: [synced()] }));
    const text = document.querySelector('main')!.textContent!;
    const at = ['Mit einem Gerät verbinden …', 'Name dieses Geräts', 'Erweitert', 'Verbund verlassen …'].map((x) => text.indexOf(x));
    expect(at).toEqual([...at].sort((a, b) => a - b));
    expect(at[0]).toBeGreaterThan(0);
  });

  it('der Fokus bleibt auf dem Knopf, während etwas läuft', async () => {
    const { api } = await show(syncStatus({ peers: [synced()] }));
    let go: () => void = () => {};
    const wait = new Promise<void>((ok) => (go = ok));
    const allow = vi.fn(async () => (await wait, syncStatus({ peers: [synced()], pairingUntil: NOW + MINUTE })));
    api.syncAllowPairing = allow;
    const b = button('Gerät hinzufügen');
    b.focus();
    fireEvent.click(b);
    expect(b).toHaveAttribute('aria-disabled', 'true');
    expect(b).not.toBeDisabled();
    fireEvent.click(b);
    expect(allow).toHaveBeenCalledOnce();
    await act(async () => go());
    expect(document.activeElement).toBe(button('Nicht mehr annehmen'));

    api.syncSetPaused = vi.fn(() => new Promise<SyncStatus>(() => {}));
    const pause = screen.getByRole('checkbox', { name: 'Pausieren' });
    pause.focus();
    fireEvent.click(pause);
    expect(pause).not.toBeDisabled();
    fireEvent.click(pause);
    expect(api.syncSetPaused).toHaveBeenCalledOnce();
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
    expect(within(imac).getByRole('button', { name: 'Jetzt vollständig prüfen' })).toHaveAttribute('aria-disabled', 'true');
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

  it('ältere Kopie: der Text vom Kern sagt, welches Gerät neu beitreten muss', async () => {
    const paused = 'Abgleich mit Mac pausiert: Mac ist hinter seinem eigenen Stand. Bitte auf Mac der Bibliothek neu beitreten.';
    await show(syncStatus({ peers: [away({ problem: 'behind_own_history', paused, lastError: paused })] }));
    const card = screen.getByRole('listitem');
    expect(card).toHaveTextContent('ältere Kopie');
    expect(within(card).getAllByText(paused)[0].closest('details')).toBeNull();
    expect(card).not.toHaveTextContent('Versionen');
  });

  it('Fehler bei stehender Verbindung: sichtbar, mit Neuabgleich und Einzelheiten', async () => {
    const { api } = await show(syncStatus({ peers: [synced({ problem: 'other', lastError: 'Anhang ab12 kam 3-mal beschädigt an' })] }));
    const card = screen.getByRole('listitem');
    expect(card).toHaveTextContent('etwas ließ sich nicht übertragen');
    expect(card).toHaveTextContent('„Alles neu abgleichen“');
    expect(within(card).getByText(/beschädigt an/).closest('details')).not.toHaveAttribute('open');
    await click('Alles neu abgleichen');
    expect(api.calls).toEqual(['syncResync:dev-mac']);
  });

  it('Esc während einer bestätigten Aktion erreicht die App nicht', async () => {
    const outside = vi.fn();
    window.addEventListener('keydown', outside);
    const { api } = await show(syncStatus({ peers: [synced()] }));
    api.syncRemovePeer = vi.fn(() => new Promise<SyncStatus>(() => {}));
    await click('Entfernen …');
    await click('Ja, entfernen');
    fireEvent.keyDown(button('Abbrechen'), { key: 'Escape' });
    expect(outside).not.toHaveBeenCalled();
    expect(screen.getByRole('group', { name: 'Mac entfernen' })).toBeInTheDocument();
    window.removeEventListener('keydown', outside);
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

  it('listet, was zu entscheiden ist, und nennt Löschfragen als Zahl', async () => {
    const { api } = await show(null);
    await act(async () => {
      await personClash(api, { company: 'Dort' }, { company: 'Hier' });
      api.putSync(syncStatus({ peers: [synced()], openQuestions: 1 }));
    });
    // Direkt unter der Zustandszeile, nicht zwischen den Hinweisen.
    const list = document.querySelector('.wl-sync__line')!.nextElementSibling as HTMLElement;
    expect(list).toBe(screen.getByRole('region', { name: 'Zu entscheiden' }));
    expect(within(list).getAllByRole('button').map((b) => b.textContent)).toEqual(['Anna BergerFirma: Hier']);
    expect(screen.getByText('Eine Notiz wurde auf einem Gerät endgültig gelöscht und auf dem anderen weiter bearbeitet. Sie bleibt, wo es sie noch gibt; entscheiden kannst du das in einer späteren Version.')).toBeInTheDocument();
  });

  it('offene Löschfragen sind kein Unterschied, und mehrere nennt die Ansicht als Zahl', async () => {
    await show(syncStatus({ peers: [synced({ openQuestions: 2, lastCheck: report() })], openQuestions: 2 }));
    expect(screen.getByText(/2 Notizen wurden auf einem Gerät endgültig gelöscht/)).toBeInTheDocument();
    expect(state()).toMatch(/^Abgeglichen mit Mac/);
  });

  it('holt das andere Gerät noch Anhänge, heißt es nicht „Abgeglichen“', async () => {
    await show(syncStatus({ peers: [synced({ sendingFiles: true })] }));
    expect(state()).toBe('Überträgt Anhänge an Mac …');
    expect(screen.getByRole('listitem')).toHaveTextContent('Überträgt Anhänge …');
    expect(screen.getByRole('listitem')).not.toHaveTextContent('Abgeglichen');
  });

  it('nicht erreichbar nennt auch den neuen Schlüssel', async () => {
    await show(syncStatus({ peers: [away()] }));
    expect(screen.getByRole('listitem')).toHaveTextContent('Hat es inzwischen einen neuen Schlüssel, verbinde die beiden neu.');
  });
});

describe('Prüfen', () => {
  const checkedAt = new Date(2026, 11, 22, 14, 32).getTime();
  const same = report({ checkedAt });
  const differs = report({ checkedAt, equal: false, repaired: 2, differing: 7, titles: ['Steuer', 'Garten'] });
  type Report = typeof same;

  it('alles gleich', async () => {
    const { api } = await show(syncStatus({ peers: [synced()] }));
    let done: (r: Report) => void = () => {};
    api.syncCheck = vi.fn(() => new Promise<Report>((ok) => (done = ok)));
    button('Jetzt vollständig prüfen').focus();
    await click('Jetzt vollständig prüfen');
    expect(button('Wird geprüft …')).toHaveAttribute('aria-disabled', 'true');
    expect(button('Alles neu abgleichen')).toHaveAttribute('aria-disabled', 'true');
    await act(async () => done(same));
    expect(document.activeElement).toBe(button('Jetzt vollständig prüfen'));
    const card = screen.getByRole('listitem');
    expect(card).toHaveTextContent('Alles gleich: 1.234 Notizen, 56 Personen, 789 Anhänge, geprüft um 14:32');
    expect(card).toHaveTextContent('Themen und der Papierkorb');
    expect(document.querySelector('[role=status]')).toHaveTextContent('Alles gleich');
    expect(api.syncCheck).toHaveBeenCalledWith('dev-mac');
    noButton('Diagnose speichern …');
  });

  it('dasselbe Ergebnis noch einmal wird noch einmal vorgelesen', async () => {
    const { api } = await show(syncStatus({ peers: [synced()] }));
    let number = 1;
    api.syncCheck = vi.fn(async () => report({ checkedAt, number: number++ }));
    const said = () => document.querySelector('[role=status]')!.firstElementChild!;
    await click('Jetzt vollständig prüfen');
    const first = said();
    expect(first).toHaveTextContent('Alles gleich');
    await click('Jetzt vollständig prüfen');
    expect(said()).toHaveTextContent('Alles gleich');
    expect(said()).not.toBe(first);
  });

  it('Abweichungen, mit Diagnose', async () => {
    const { api } = await show(syncStatus({ peers: [synced()] }));
    api.syncResync = vi.fn(async () => differs);
    await click('Alles neu abgleichen');
    const card = screen.getByRole('listitem');
    expect(card).toHaveTextContent('7 Einträge weichen noch ab');
    expect(card).toHaveTextContent('Darunter: „Steuer“, „Garten“');
    // Der grüne Zustand daneben wäre falsch.
    expect(state()).toBe('Mac und dieses Gerät haben nicht denselben Inhalt');
    expect(card).not.toHaveTextContent('Abgeglichen');
    expect(card).toHaveTextContent('2 Abweichungen wurden behoben');
    api.syncSaveDiagnostic = vi.fn(async () => '/home/a/weile-sync-1.json');
    await click('Diagnose speichern …');
    expect(card).toHaveTextContent('Gespeichert: /home/a/weile-sync-1.json');
  });

  it('hilft Abgleichen nicht, steht da, was hilft, auch wenn die Prüfung mit einem Fehler endete', async () => {
    const advice = 'Dieses Gerät benutzt eine ältere Kopie der Bibliothek. Bitte neu beitreten.';
    const { api } = await show(syncStatus({ peers: [synced()] }));
    api.syncCheck = vi.fn(async () => Promise.reject(syncError('behind_own_history', advice)));
    await click('Jetzt vollständig prüfen');
    const card = screen.getByRole('listitem');
    expect(card).toHaveTextContent(advice);
    // Der Bericht dazu überholt den Fehler, sagt aber dasselbe.
    await act(async () => api.putSync(syncStatus({ peers: [synced({ lastCheck: { ...differs, number: 9, advice } })] })));
    expect(card).toHaveTextContent('7 Einträge weichen noch ab');
    expect(card).toHaveTextContent(advice);
    expect(card).not.toHaveTextContent('Versuche es mit');
  });

  it('Fortschritt und Ergebnis überstehen das Verlassen der Ansicht', async () => {
    const api = createMemoryApi(() => NOW);
    api.putSync(syncStatus({ peers: [synced()] }));
    let done: (r: Report) => void = () => {};
    api.syncCheck = vi.fn(() => new Promise<Report>((ok) => (done = ok)));
    const view = () => render(<SyncView api={api} now={() => NOW} />);
    let shown = view();
    fireEvent.click(await screen.findByRole('button', { name: 'Jetzt vollständig prüfen' }));
    shown.unmount();
    shown = view();
    expect(await screen.findByRole('button', { name: 'Wird geprüft …' })).toBeInTheDocument();
    shown.unmount();
    await act(async () => done(differs));
    shown = view();
    expect(await screen.findByText('7 Einträge weichen noch ab.')).toBeInTheDocument();
    button('Diagnose speichern …');
    shown.unmount();
    // Auch ein Ausgang ohne Ergebnis.
    api.syncCheck = vi.fn(async () => Promise.reject(syncError('still_editing', 'roh')));
    shown = view();
    fireEvent.click(await screen.findByRole('button', { name: 'Jetzt vollständig prüfen' }));
    shown.unmount();
    view();
    expect(await screen.findByText(/werden gerade Notizen bearbeitet/, { selector: 'p' })).toBeInTheDocument();
  });

  it('nach dem Neuladen des Fensters sagt es der Zustand', async () => {
    const { api } = await show(syncStatus({ peers: [synced({ checking: true })] }));
    expect(button('Wird geprüft …')).toBeInTheDocument();
    await act(async () => api.putSync(syncStatus({ peers: [synced({ lastCheck: same })] })));
    expect(button('Jetzt vollständig prüfen')).toBeInTheDocument();
    expect(screen.getByText(/Alles gleich/, { selector: 'li *' })).toBeInTheDocument();
    expect(document.querySelector('[role=status]')).toHaveTextContent('Alles gleich');
  });

  it('die kurze Prüfung weiß nur, dass es einen Unterschied gibt', async () => {
    await show(syncStatus({ peers: [synced({ lastCheck: report({ checkedAt, equal: false }) })] }));
    expect(screen.getByRole('listitem')).toHaveTextContent('„Jetzt vollständig prüfen“');
    expect(screen.getByRole('listitem')).not.toHaveTextContent('0 Einträge');
  });

  it('ein Ergebnis von gestern nennt den Tag', async () => {
    await show(syncStatus({ peers: [synced({ lastCheck: report({ checkedAt: checkedAt - 24 * HOUR }) })] }));
    expect(screen.getByRole('listitem')).toHaveTextContent('geprüft am Mo., 21. Dez., 14:32');
  });

  it('es wird noch geschrieben: eigener Text, kein Fehler', async () => {
    const { api } = await show(syncStatus({ peers: [synced()] }));
    api.syncCheck = vi.fn(async () => Promise.reject(syncError('still_editing', 'roh')));
    await click('Jetzt vollständig prüfen');
    expect(screen.getByText(/werden gerade Notizen bearbeitet/, { selector: 'p' })).toBeInTheDocument();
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
    expect(screen.getByText(/Der neue Schlüssel ist da/, { selector: 'p *' })).toBeInTheDocument();
  });

  it.each([
    ['no_device_id', /Zugriffsrechte .* prüfen/],
    ['no_library_id', /noch nicht für Sync vorbereitet/],
    ['other', /noch einmal versuchen/],
  ] as const)('%s sagt, was los und was zu tun ist', async (problem, text) => {
    await show(broken({ problem }));
    const box = screen.getByRole('group', { name: 'Störung' });
    expect(box).toHaveTextContent(text);
    // Das Fenster zu schließen genügt nicht: Weile läuft im Hintergrund weiter.
    expect(box).toHaveTextContent('ganz beenden (Strg+Q) und wieder öffnen');
    expect(within(box).getByText('Rohtext').closest('details')).not.toHaveAttribute('open');
  });
});

it('die Rückfrage zum neuen Schlüssel übersteht eine Änderung des Zustands', async () => {
  const removed = syncStatus({ removedHere: true });
  const { api } = await show(removed);
  const ask = () => screen.getAllByRole('group', { name: 'Neuen Schlüssel erzeugen' });
  await click('Neuen Schlüssel erzeugen …');
  for (const next of [syncStatus(), syncStatus({ running: false, problem: 'keychain_unavailable', error: 'x' }), removed]) {
    await act(async () => api.putSync(next));
    expect(ask()).toHaveLength(1);
  }
  await click('Abbrechen');
  // Auch aus „Erweitert“ heraus.
  await act(async () => api.putSync(syncStatus()));
  await click('Neuen Schlüssel erzeugen …');
  await act(async () => api.putSync(removed));
  expect(ask()).toHaveLength(1);
});

describe('Verlassen', () => {
  it('ohne gekoppeltes Gerät heißt es „Sync ausschalten“ und fragt nicht', async () => {
    const { api } = await show(syncStatus());
    noButton(/verlassen/);
    await click('Sync ausschalten');
    expect(api.calls).toEqual(['syncLeave']);
    expect(state()).toBe('Sync ist aus');
  });

  it('fragt nach und nennt, wen es nicht erreicht hat', async () => {
    const { api } = await show(syncStatus({ peers: [synced(), away({ deviceId: 'b', name: 'iMac' })] }));
    await click('Verbund verlassen …');
    const ask = screen.getByRole('group', { name: 'Verbund verlassen' });
    expect(ask).toHaveTextContent('Notizen bleiben auf diesem Gerät');
    expect(ask).toHaveTextContent('noch nicht abgeglichen');
    expect(ask).toHaveTextContent('„Wieder verbinden“; ersetzt wird dabei nichts');
    expect(ask).not.toHaveTextContent('beitreten');
    api.syncLeave = vi.fn(async () => {
      api.putSync(syncOff());
      return ['iMac'];
    });
    await click('Ja, verlassen');
    expect(screen.getByText(/iMac war nicht zu erreichen/, { selector: 'p *' })).toHaveTextContent('dort von Hand entfernen');
    expect(state()).toBe('Sync ist aus');
    expect(document.activeElement).toBe(screen.getByRole('heading', { level: 1 }));
  });

  it('„Wird ausgeschaltet …“ nur, solange es geschieht', async () => {
    const { api } = await show(syncStatus());
    await act(async () => api.putSync(syncStatus({ busy: true })));
    expect(button('Sync ausschalten')).toHaveAttribute('aria-disabled', 'true');
    noButton('Wird ausgeschaltet …');
    await act(async () => api.putSync(syncStatus()));
    let left: (names: string[]) => void = () => {};
    api.syncLeave = () => new Promise((ok) => (left = ok));
    await click('Sync ausschalten');
    expect(button('Wird ausgeschaltet …')).toBeInTheDocument();
    await act(async () => left([]));
  });

  it('nach dem Verlassen: gleiche Bibliothek heißt „Wieder verbinden“, und ein neuer Versuch räumt den Hinweis weg', async () => {
    const { api } = await show(syncStatus({ peers: [synced()] }));
    api.syncLeave = async () => {
      api.putSync(syncOff());
      return [];
    };
    await click('Verbund verlassen …');
    await click('Ja, verlassen');
    const left = () => screen.queryByText('Dieses Gerät hat den Verbund verlassen.', { selector: '.wl-notice *' });
    expect(left()).toBeInTheDocument();
    const mac = { deviceId: 'dev-mac', name: 'Mac', sameLibrary: true, paired: false };
    await act(async () => api.putSync(syncStatus({ found: [mac] })));
    expect(screen.getByText(/Mac: dieselbe Bibliothek/)).toHaveTextContent('ersetzt wird nichts');
    expect(screen.queryByText(/Notizen werden beim ersten Verbinden ersetzt/)).toBeNull();
    await act(async () => api.putSync(syncStatus({ found: [mac, { ...mac, deviceId: 'x', name: 'iMac', sameLibrary: false }] })));
    expect(screen.getByText(/Notizen werden beim ersten Verbinden ersetzt/)).toBeInTheDocument();
    await act(async () => api.putSync(syncStatus({ pairing: { code: '012345', name: 'Mac', confirmed: false, incoming: true, joining: false } })));
    expect(left()).toBeNull();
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
  expect(screen.getByRole('main')).toHaveTextContent('whose notes should stay');
  expect(state()).toBe('Mac not reachable for 3 hr');
});
