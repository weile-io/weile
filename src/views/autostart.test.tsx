import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { createMemoryApi } from '../api/memory';
import type { AutostartStatus } from '../api/types';
import { App } from '../App';

vi.mock('../editor/Editor', () => ({
  Editor: () => <div data-testid="editor" />,
}));

const BASE = new Date(2026, 11, 6, 14, 0).getTime();

function desktopApi(initial: AutostartStatus = { enabled: false, note: null }) {
  const api = createMemoryApi(() => BASE);
  let status = initial;
  api.autostartStatus = async () => status;
  api.setAutostart = vi.fn(async (enabled: boolean) => {
    status = { ...status, enabled };
    return status;
  });
  return api;
}

async function openSection() {
  fireEvent.keyDown(window, { key: '/', ctrlKey: true });
  return screen.findByRole('region', { name: 'Autostart' });
}

describe('Autostart', () => {
  it('schaltet ein und aus, zeigt Hinweise', async () => {
    const api = desktopApi({ enabled: false, note: 'Entwicklungsversion: …' });
    render(<App api={api} now={() => BASE} />);
    const section = await openSection();
    expect(within(section).getByText('Entwicklungsversion: …')).toBeInTheDocument();
    const box = within(section).getByRole('checkbox', { name: /Beim Anmelden starten/ });
    expect(box).not.toBeChecked();
    fireEvent.click(box);
    await waitFor(() => expect(box).toBeChecked());
    expect(api.setAutostart).toHaveBeenCalledWith(true);
    fireEvent.click(box);
    await waitFor(() => expect(box).not.toBeChecked());
    expect(api.setAutostart).toHaveBeenLastCalledWith(false);
  });

  it('meldet Fehler beim Umschalten und beim Lesen', async () => {
    const api = desktopApi();
    api.setAutostart = async () => {
      throw new Error('Autostart nicht geändert: kein Zugriff');
    };
    render(<App api={api} now={() => BASE} />);
    const section = await openSection();
    fireEvent.click(within(section).getByRole('checkbox', { name: /Beim Anmelden/ }));
    expect(await within(section).findByText(/kein Zugriff/)).toBeInTheDocument();
    expect(within(section).getByRole('checkbox', { name: /Beim Anmelden/ })).not.toBeChecked();
  });

  it('Lesefehler: Abschnitt mit Meldung, ohne Schalter', async () => {
    const api = desktopApi();
    api.autostartStatus = async () => {
      throw new Error('Registry gesperrt');
    };
    render(<App api={api} now={() => BASE} />);
    const section = await openSection();
    expect(within(section).getByText(/Registry gesperrt/)).toBeInTheDocument();
    expect(within(section).queryByRole('checkbox')).toBeNull();
  });

  it('Browser-Vorschau: kein Abschnitt, Attrappe lehnt ab', async () => {
    const api = createMemoryApi(() => BASE);
    expect(await api.autostartStatus()).toBeNull();
    await expect(api.setAutostart(true)).rejects.toThrow(/Desktop-App/);
    render(<App api={api} now={() => BASE} />);
    fireEvent.keyDown(window, { key: '/', ctrlKey: true });
    await screen.findByRole('dialog', { name: 'Tastenkürzel' });
    expect(screen.queryByRole('region', { name: 'Autostart' })).toBeNull();
  });
});
