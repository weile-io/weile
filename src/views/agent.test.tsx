import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { createMemoryApi } from '../api/memory';
import type { AgentStatus } from '../api/types';
import { App } from '../App';
import { claudeCodeCommand } from './SettingsView';
import { completePerson } from '../lib/people';

vi.mock('../editor/Editor', () => ({
  Editor: () => <div data-testid="editor" />,
}));

const BASE = new Date(2026, 11, 6, 14, 0).getTime();
const TOKEN = 'a'.repeat(64);

function agentApi(initial: Partial<AgentStatus> = {}) {
  const api = createMemoryApi(() => BASE);
  let status: AgentStatus = {
    enabled: false,
    running: false,
    allowWrite: false,
    peopleDetails: false,
    port: 47321,
    defaultPort: 47321,
    url: null,
    token: null,
    error: null,
    ...initial,
  };
  const on = (s: Partial<AgentStatus>) => {
    status = { ...status, ...s };
    return status;
  };
  api.agentStatus = async () => status;
  api.setAgentAccess = vi.fn(async (enabled: boolean) =>
    on(enabled ? { enabled, running: true, url: 'http://127.0.0.1:47321/mcp', token: TOKEN } : { enabled, running: false, url: null }),
  );
  api.setAgentAllowWrite = vi.fn(async (allowWrite: boolean) => on({ allowWrite }));
  api.setAgentPeopleDetails = vi.fn(async (peopleDetails: boolean) => on({ peopleDetails }));
  api.renewAgentToken = vi.fn(async () => on({ token: 'b'.repeat(64) }));
  return api;
}

function openSettings() {
  fireEvent.keyDown(window, { key: ',', ctrlKey: true });
}

describe('Zugang für KI-Agenten', () => {
  it('ist in der Browser-Vorschau nicht sichtbar', async () => {
    const api = createMemoryApi(() => BASE);
    render(<App api={api} now={() => BASE} />);
    await screen.findByText('Noch keine Dokumente.');
    openSettings();
    await screen.findByRole('main', { name: 'Einstellungen' });
    expect(screen.queryByRole('region', { name: 'Zugang für KI-Agenten' })).toBeNull();
    await expect(api.setAgentAccess(true)).rejects.toThrow(/Desktop-App/);
  });

  it('einschalten zeigt Adresse, verdecktes Token und den Befehl für Claude Code', async () => {
    const api = agentApi();
    render(<App api={api} now={() => BASE} />);
    openSettings();
    const box = await screen.findByRole('checkbox', { name: /KI-Agenten dürfen/ });
    expect(box).not.toBeChecked();
    expect(screen.queryByText('http://127.0.0.1:47321/mcp')).toBeNull();

    fireEvent.click(box);
    await waitFor(() => expect(box).toBeChecked());
    expect(api.setAgentAccess).toHaveBeenCalledWith(true);
    expect(screen.getByText('http://127.0.0.1:47321/mcp')).toBeInTheDocument();
    expect(screen.queryByText(TOKEN)).toBeNull();
    const field = screen.getByLabelText(/Für Claude Code/) as HTMLInputElement;
    expect(field.value).not.toContain(TOKEN);

    fireEvent.click(screen.getByRole('button', { name: 'Anzeigen' }));
    expect(screen.getByText(TOKEN)).toBeInTheDocument();
    expect(field.value).toBe(claudeCodeCommand('http://127.0.0.1:47321/mcp', TOKEN));

    fireEvent.click(screen.getByRole('button', { name: 'Neu erzeugen' }));
    expect(await screen.findByText('b'.repeat(64))).toBeInTheDocument();
  });

  it('Schreibrecht lässt sich getrennt erlauben', async () => {
    const api = agentApi({ enabled: true, running: true, url: 'http://127.0.0.1:47321/mcp', token: TOKEN });
    render(<App api={api} now={() => BASE} />);
    openSettings();
    const write = await screen.findByRole('checkbox', { name: /Neue Notizen und Personen anlegen/ });
    expect(write).not.toBeChecked();
    fireEvent.click(write);
    await waitFor(() => expect(write).toBeChecked());
    expect(api.setAgentAllowWrite).toHaveBeenCalledWith(true);
  });

  it('Kontaktdaten von Personen sind getrennt freizugeben und standardmäßig aus', async () => {
    const api = agentApi({ enabled: true, running: true, url: 'http://127.0.0.1:47321/mcp', token: TOKEN });
    render(<App api={api} now={() => BASE} />);
    openSettings();
    const details = await screen.findByRole('checkbox', { name: /Kontaktdaten von Personen/ });
    expect(details).not.toBeChecked();
    fireEvent.click(details);
    await waitFor(() => expect(details).toBeChecked());
    expect(api.setAgentPeopleDetails).toHaveBeenCalledWith(true);
    expect(api.setAgentAllowWrite).not.toHaveBeenCalled();
  });

  it('zeigt Fehler, z. B. belegten Port', async () => {
    const api = agentApi({ enabled: true, running: false, error: 'Port 47321 ist schon belegt (anderes Programm?).' });
    render(<App api={api} now={() => BASE} />);
    openSettings();
    expect(await screen.findByText(/Port 47321 ist schon belegt/)).toBeInTheDocument();
    expect(screen.queryByLabelText(/Für Claude Code/)).toBeNull();
  });

  it('Personenliste lädt neu, wenn ein Agent eine Person anlegt', async () => {
    const api = agentApi();
    render(<App api={api} now={() => BASE} />);
    fireEvent.click(await screen.findByRole('button', { name: 'Personen' }));
    await screen.findByText(/Noch keine Personen/);
    await api.createPerson(completePerson({ firstName: "Sepp", lastName: "Huber" }));
    act(() => api.emit('documents-changed'));
    expect(await screen.findByText('Sepp Huber')).toBeInTheDocument();
  });

  it('Timeline lädt neu, wenn ein Agent ein Dokument anlegt', async () => {
    const api = agentApi();
    render(<App api={api} now={() => BASE} />);
    await screen.findByText('Noch keine Dokumente.');
    const m = await api.createDocument('Europe/Berlin', BASE - 3_600_000);
    await api.setTitle(m.id, 'Vom Agenten');
    act(() => api.emit('documents-changed'));
    expect(await screen.findByText('Vom Agenten')).toBeInTheDocument();
  });
});
