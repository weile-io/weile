import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { createMemoryApi } from '../api/memory';
import type { AgentStatus, BackupStatus, LibraryStatus } from '../api/types';
import { App } from '../App';
import { appMenu } from '../test/menu';

vi.mock('../editor/Editor', () => ({
  Editor: () => <div data-testid="editor" />,
}));

const BASE = new Date(2026, 11, 6, 14, 0).getTime();

function desktopApi() {
  const api = createMemoryApi(() => BASE);
  let agent: AgentStatus = {
    enabled: true,
    running: true,
    allowWrite: false,
    allowPeople: false,
    allowEdit: false,
    peopleDetails: false,
    allowTrash: false,
    allowPeopleEdit: false,
    allowFilesRead: false,
    allowFiles: false,
    importDir: null,
    port: 47321,
    defaultPort: 47323,
    url: 'http://127.0.0.1:47321/mcp',
    token: 'a'.repeat(64),
    claudeDesktop: { name: 'weile', program: '/usr/bin/weile', found: true, added: false },
    error: null,
  };
  const library: LibraryStatus = {
    dir: '/home/x/Weile',
    isDefault: true,
    syncService: null,
    previous: null,
    defaultHasLibrary: true,
  } as LibraryStatus;
  const backups: BackupStatus = { dir: '/home/x/Weile/backups', isDefault: true, backups: [], warnings: [], second: null };
  api.backgroundStatus = async () => ({ enabled: true, asked: true });
  api.agentStatus = async () => agent;
  api.setAgentPort = vi.fn(async (port: number) => {
    agent = { ...agent, port, url: `http://127.0.0.1:${port}/mcp` };
    return agent;
  });
  api.libraryStatus = async () => library;
  api.backupStatus = async () => backups;
  return api;
}

describe('Einstellungen', () => {
  it('öffnen sich über das Menü und mit Strg/⌘ + ,', async () => {
    const api = desktopApi();
    render(<App api={api} now={() => BASE} />);
    await appMenu(/^Einstellungen/);
    const page = await screen.findByRole('main', { name: 'Einstellungen' });
    for (const group of ['Allgemein', 'Daten', 'KI-Agenten']) {
      expect(within(page).getByRole('heading', { name: group })).toBeInTheDocument();
    }
    expect(screen.getByText('Einstellungen', { selector: '.wl-nav__item' })).toBeInTheDocument();

    fireEvent.keyDown(window, { key: 'Escape' });
    await waitFor(() => expect(screen.queryByRole('main', { name: 'Einstellungen' })).toBeNull());
    fireEvent.keyDown(window, { key: ',', metaKey: true });
    expect(await screen.findByRole('main', { name: 'Einstellungen' })).toBeInTheDocument();
  });

  it('die Tastenkürzel-Übersicht enthält keine Einstellungen mehr, verweist aber darauf', async () => {
    const api = desktopApi();
    render(<App api={api} now={() => BASE} />);
    fireEvent.keyDown(window, { key: '/', ctrlKey: true });
    const dialog = await screen.findByRole('dialog', { name: 'Tastenkürzel' });
    expect(within(dialog).getByText(/stehen unter „Einstellungen“/)).toBeInTheDocument();
    expect(within(dialog).queryByRole('checkbox')).toBeNull();
    // Strg/⌘ + , schließt die Übersicht und öffnet die Einstellungen.
    fireEvent.keyDown(window, { key: ',', ctrlKey: true });
    expect(await screen.findByRole('main', { name: 'Einstellungen' })).toBeInTheDocument();
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('Daten: zeigt Speicherort und Backup-Ordner und führt zu den eigenen Ansichten', async () => {
    const api = desktopApi();
    render(<App api={api} now={() => BASE} />);
    fireEvent.keyDown(window, { key: ',', ctrlKey: true });
    expect(await screen.findByText('/home/x/Weile')).toBeInTheDocument();
    expect(screen.getByText('/home/x/Weile/backups')).toBeInTheDocument();
    expect(screen.getByText(/0 Backups vorhanden/)).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Backups und Zielordner …' }));
    expect(await screen.findByRole('heading', { name: 'Backups', level: 1 })).toBeInTheDocument();
    fireEvent.keyDown(window, { key: '[', ctrlKey: true });
    fireEvent.click(await screen.findByRole('button', { name: 'Speicherort ändern …' }));
    expect(await screen.findByRole('heading', { name: 'Speicherort', level: 1 })).toBeInTheDocument();
  });

  it('KI-Agenten: Port ändern, ungültige Eingaben werden abgelehnt', async () => {
    const api = desktopApi();
    render(<App api={api} now={() => BASE} />);
    fireEvent.keyDown(window, { key: ',', ctrlKey: true });
    const field = (await screen.findByLabelText('Port')) as HTMLInputElement;
    expect(field.value).toBe('47321');
    // Der Hinweis nennt den Standardport der Umgebung (hier DEV), nicht fest 47321.
    expect(screen.getByText(/^Standard 47323;/)).toBeInTheDocument();
    const apply = screen.getByRole('button', { name: 'Übernehmen' });
    expect(apply).toBeDisabled();

    fireEvent.change(field, { target: { value: '80' } });
    fireEvent.click(apply);
    expect(await screen.findByText(/zwischen 1024 und 65535/)).toBeInTheDocument();
    expect(api.setAgentPort).not.toHaveBeenCalled();

    fireEvent.change(field, { target: { value: '48000' } });
    fireEvent.submit(field.closest('form')!);
    await waitFor(() => expect(api.setAgentPort).toHaveBeenCalledWith(48000));
    expect(await screen.findByText('http://127.0.0.1:48000/mcp')).toBeInTheDocument();
    expect(screen.queryByText(/zwischen 1024 und 65535/)).toBeNull();
  });

  it('beim Aufnehmen des Schnellnotiz-Kürzels lösen Strg+K und Strg+, nichts aus', async () => {
    const api = desktopApi();
    api.quickNoteStatus = async () => ({ shortcut: 'CommandOrControl+Alt+N', active: true, error: null, note: null });
    const set = vi.fn(async (s: string) => ({ shortcut: s, active: true, error: null, note: null }));
    api.setQuickNoteShortcut = set;
    render(<App api={api} now={() => BASE} />);
    fireEvent.keyDown(window, { key: ',', ctrlKey: true });
    fireEvent.click(await screen.findByRole('button', { name: 'Ändern …' }));
    fireEvent.keyDown(screen.getByRole('textbox', { name: 'Neue Tastenkombination drücken' }), {
      key: 'k',
      code: 'KeyK',
      ctrlKey: true,
    });
    await waitFor(() => expect(set).toHaveBeenCalledWith('Control+KeyK'));
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('Browser-Vorschau: Hinweis, keine leeren Desktop-Abschnitte', async () => {
    const api = createMemoryApi(() => BASE);
    render(<App api={api} now={() => BASE} />);
    fireEvent.keyDown(window, { key: ',', ctrlKey: true });
    expect(await screen.findByText(/gibt es nur in der Desktop-App\.$/)).toBeInTheDocument();
    expect(screen.queryByRole('region', { name: 'Zugang für KI-Agenten' })).toBeNull();
    await expect(api.setAgentPort(48000)).rejects.toThrow(/Desktop-App/);
  });
});
