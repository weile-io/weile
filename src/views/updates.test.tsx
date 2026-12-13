import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { createMemoryApi } from '../api/memory';
import type { UpdateProgress, UpdateStatus } from '../api/types';
import { App } from '../App';
import { registerFlusher } from '../lib/pendingSaves';
import { progressText } from '../lib/update';

vi.mock('../editor/Editor', () => ({
  Editor: () => <div data-testid="editor" />,
}));

const BASE = new Date(2026, 11, 6, 14, 0).getTime();

const STATUS: UpdateStatus = {
  currentVersion: '0.2.0',
  configured: true,
  autoCheck: true,
  checking: false,
  installing: false,
  available: null,
  lastCheck: null,
  error: null,
  note: null,
};

/** Desktop-Attrappe mit Update-Ereignissen zum Auslösen. */
function desktopApi(initial: Partial<UpdateStatus> = {}) {
  const api = createMemoryApi(() => BASE);
  let status: UpdateStatus = { ...STATUS, ...initial };
  const onStatus = new Set<(s: UpdateStatus) => void>();
  const onProgress = new Set<(p: UpdateProgress) => void>();
  api.backgroundStatus = async () => ({ enabled: true, asked: true });
  api.updateStatus = async () => status;
  api.setUpdateCheck = vi.fn(async (enabled: boolean) => (status = { ...status, autoCheck: enabled }));
  api.checkForUpdate = vi.fn(async () => (status = { ...status, lastCheck: BASE }));
  api.installUpdate = vi.fn(async () => {});
  api.onUpdateStatus = (h) => {
    onStatus.add(h);
    return () => onStatus.delete(h);
  };
  api.onUpdateProgress = (h) => {
    onProgress.add(h);
    return () => onProgress.delete(h);
  };
  return {
    api,
    set(next: Partial<UpdateStatus>) {
      status = { ...status, ...next };
      act(() => onStatus.forEach((h) => h(status)));
    },
    progress(p: UpdateProgress) {
      act(() => onProgress.forEach((h) => h(p)));
    },
  };
}

async function openSection() {
  fireEvent.keyDown(window, { key: '/', ctrlKey: true });
  return screen.findByRole('region', { name: 'Updates' });
}

describe('progressText', () => {
  it('zeigt Prozent oder, ohne Größe, MB', () => {
    expect(progressText({ downloaded: 0, total: 200 })).toBe('Update wird geladen … 0 %');
    expect(progressText({ downloaded: 50, total: 200 })).toBe('Update wird geladen … 25 %');
    expect(progressText({ downloaded: 300, total: 200 })).toBe('Update wird geladen … 100 %');
    expect(progressText({ downloaded: 2_500_000, total: null })).toBe('Update wird geladen … 2,5 MB');
    expect(progressText({ downloaded: 1, total: 0 })).toBe('Update wird geladen … 0,0 MB');
  });
});

describe('Updates', () => {
  it('meldet ein gefundenes Update einmal und installiert nach dem Speichern', async () => {
    const { api, set, progress } = desktopApi();
    const order: string[] = [];
    const off = registerFlusher(() => void order.push('gespeichert'));
    (api.installUpdate as ReturnType<typeof vi.fn>).mockImplementation(async () => void order.push('installiert'));
    render(<App api={api} now={() => BASE} />);
    await screen.findByText('Noch keine Dokumente.');
    expect(screen.queryByText(/ist verfügbar/)).toBeNull();

    set({ available: { version: '0.3.0', notes: null } });
    const notice = await screen.findByText('Weile 0.3.0 ist verfügbar (installiert: 0.2.0).');
    fireEvent.click(screen.getByRole('button', { name: 'Hinweis schließen' }));
    expect(notice).not.toBeInTheDocument();
    // Dieselbe Version meldet die nächste Suche nicht noch einmal …
    set({ lastCheck: BASE });
    expect(screen.queryByText(/ist verfügbar/)).toBeNull();
    // … eine neuere schon.
    set({ available: { version: '0.3.1', notes: null } });
    await screen.findByText(/Weile 0\.3\.1 ist verfügbar/);
    fireEvent.click(screen.getByRole('button', { name: 'Installieren und neu starten' }));
    await waitFor(() => expect(order).toEqual(['gespeichert', 'installiert']));
    progress({ downloaded: 42, total: 100 });
    expect(await screen.findByText('Update wird geladen … 42 %')).toBeInTheDocument();
    off();
  });

  it('meldet ein schon beim Start bekanntes Update; Installationsfehler als Fehler', async () => {
    const { api } = desktopApi({ available: { version: '1.0.0', notes: null } });
    api.installUpdate = async () => {
      throw 'Update nicht installiert: Signatur passt nicht';
    };
    render(<App api={api} now={() => BASE} />);
    fireEvent.click(await screen.findByRole('button', { name: 'Installieren und neu starten' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('Signatur passt nicht');
    expect(screen.queryByText(/wird vorbereitet/)).toBeNull();
  });

  it('Einstellungen: regelmäßige Suche umschalten, jetzt suchen, Fehler und Hinweise', async () => {
    const { api, set } = desktopApi();
    render(<App api={api} now={() => BASE} />);
    const section = await openSection();
    expect(within(section).getByText('Installiert: Weile 0.2.0')).toBeInTheDocument();
    const box = within(section).getByRole('checkbox', { name: /Automatisch nach Updates suchen/ });
    expect(box).toBeChecked();
    fireEvent.click(box);
    await waitFor(() => expect(box).not.toBeChecked());
    expect(api.setUpdateCheck).toHaveBeenCalledWith(false);

    fireEvent.click(within(section).getByRole('button', { name: 'Jetzt suchen' }));
    expect(await within(section).findByText('Weile ist aktuell.')).toBeInTheDocument();
    expect(within(section).getByText(/Zuletzt gesucht/)).toBeInTheDocument();

    set({ checking: true });
    expect(within(section).getByRole('button', { name: 'Suche …' })).toBeDisabled();
    set({ checking: false, error: 'Suche nach Updates fehlgeschlagen: offline' });
    expect(within(section).getByText(/offline/)).toBeInTheDocument();
    expect(within(section).queryByText('Weile ist aktuell.')).toBeNull();

    set({ error: null, available: { version: '0.3.0', notes: 'Neu: Updates' } });
    expect(within(section).getByText('Neu: Updates')).toBeInTheDocument();
    fireEvent.click(within(section).getByRole('button', { name: 'Weile 0.3.0 installieren und neu starten' }));
    await waitFor(() => expect(api.installUpdate).toHaveBeenCalled());

    api.checkForUpdate = async () => {
      throw 'Suche nach Updates fehlgeschlagen: DNS';
    };
    fireEvent.click(within(section).getByRole('button', { name: 'Jetzt suchen' }));
    expect(await within(section).findByText(/DNS/)).toBeInTheDocument();
  });

  it('Build ohne Updates: nur Version und Hinweis, kein Schalter', async () => {
    const { api } = desktopApi({ configured: false, note: 'Dieser Build ist kein Release.' });
    render(<App api={api} now={() => BASE} />);
    const section = await openSection();
    expect(within(section).getByText('Dieser Build ist kein Release.')).toBeInTheDocument();
    expect(within(section).queryByRole('checkbox')).toBeNull();
    expect(within(section).queryByRole('button', { name: 'Jetzt suchen' })).toBeNull();
  });

  it('Palettenbefehl sucht und meldet das Ergebnis', async () => {
    const { api } = desktopApi();
    render(<App api={api} now={() => BASE} />);
    await screen.findByText('Noch keine Dokumente.');
    fireEvent.keyDown(window, { key: 'k', ctrlKey: true });
    fireEvent.click(await screen.findByText('Nach Updates suchen'));
    expect(await screen.findByText('Weile 0.2.0 ist aktuell.')).toBeInTheDocument();

    api.checkForUpdate = async () => ({ ...STATUS, available: { version: '0.3.0', notes: null } });
    fireEvent.keyDown(window, { key: 'k', ctrlKey: true });
    fireEvent.click(await screen.findByText('Nach Updates suchen'));
    expect(await screen.findByText(/Weile 0\.3\.0 ist verfügbar/)).toBeInTheDocument();

    api.checkForUpdate = async () => {
      throw 'Suche nach Updates fehlgeschlagen: offline';
    };
    fireEvent.keyDown(window, { key: 'k', ctrlKey: true });
    fireEvent.click(await screen.findByText('Nach Updates suchen'));
    expect(await screen.findByRole('alert')).toHaveTextContent('offline');
  });

  it('Browser-Vorschau: kein Abschnitt, kein Befehl, Attrappe lehnt ab', async () => {
    const api = createMemoryApi(() => BASE);
    expect(await api.updateStatus()).toBeNull();
    await expect(api.checkForUpdate()).rejects.toThrow(/Desktop-App/);
    await expect(api.setUpdateCheck(true)).rejects.toThrow(/Desktop-App/);
    await expect(api.installUpdate()).rejects.toThrow(/Desktop-App/);
    expect(api.onUpdateStatus(() => {})).toBeTypeOf('function');
    expect(api.onUpdateProgress(() => {})).toBeTypeOf('function');
    render(<App api={api} now={() => BASE} />);
    fireEvent.keyDown(window, { key: 'k', ctrlKey: true });
    await screen.findByRole('dialog');
    expect(screen.queryByText('Nach Updates suchen')).toBeNull();
    fireEvent.keyDown(window, { key: 'k', ctrlKey: true });
    fireEvent.keyDown(window, { key: '/', ctrlKey: true });
    await screen.findByRole('dialog', { name: 'Tastenkürzel' });
    expect(screen.queryByRole('region', { name: 'Updates' })).toBeNull();
  });
});
