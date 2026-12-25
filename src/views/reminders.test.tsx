import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { createMemoryApi } from '../api/memory';
import type { ReminderSettings } from '../api/types';
import { App } from '../App';

vi.mock('../editor/Editor', () => ({
  Editor: () => <div data-testid="editor" />,
}));

const BASE = new Date(2026, 11, 6, 14, 0).getTime();

function desktopApi(initial: ReminderSettings = { enabled: true, allDayTime: '09:00' }) {
  const api = createMemoryApi(() => BASE);
  let settings = initial;
  api.reminderSettings = async () => settings;
  api.setReminderSettings = vi.fn(async (change: Partial<ReminderSettings>) => {
    const next = { ...settings, ...change };
    if (!/^\d{2}:\d{2}$/.test(next.allDayTime)) throw new Error(`Ungültige Uhrzeit: ${next.allDayTime}`);
    settings = next;
    return settings;
  });
  api.testNotification = vi.fn(async () => {});
  return api;
}

async function openSettings() {
  fireEvent.keyDown(window, { key: ',', ctrlKey: true });
  return screen.findByRole('region', { name: 'Erinnerungen' });
}

describe('Erinnerungen', () => {
  it('Klick auf eine Meldung (Ereignis vom Backend) öffnet die Aufgabenansicht', async () => {
    const api = desktopApi();
    render(<App api={api} now={() => BASE} />);
    act(() => api.emit('open-tasks'));
    expect(await screen.findByRole('heading', { name: 'Aufgaben' })).toBeInTheDocument();
  });

  it('Einstellungen: abschalten, Uhrzeit ändern, Probemeldung', async () => {
    const api = desktopApi();
    render(<App api={api} now={() => BASE} />);
    const section = await openSettings();
    const box = within(section).getByRole('checkbox', { name: /Bei Fälligkeit/ });
    expect(box).toBeChecked();

    const time = within(section).getByLabelText('Uhrzeit für ganztägige Aufgaben');
    expect(time).toHaveValue('09:00');
    fireEvent.change(time, { target: { value: '07:30' } });
    fireEvent.blur(time);
    await waitFor(() => expect(api.setReminderSettings).toHaveBeenCalledWith({ allDayTime: '07:30' }));
    fireEvent.blur(time); // unverändert: kein zweiter Aufruf
    expect(api.setReminderSettings).toHaveBeenCalledTimes(1);

    fireEvent.click(box);
    await waitFor(() => expect(box).not.toBeChecked());
    expect(api.setReminderSettings).toHaveBeenLastCalledWith({ enabled: false });
    expect(await api.reminderSettings()).toEqual({ enabled: false, allDayTime: '07:30' });
    expect(time).toBeDisabled();

    fireEvent.click(within(section).getByRole('button', { name: 'Probemeldung' }));
    expect(await within(section).findByText(/Gesendet/)).toBeInTheDocument();
    expect(api.testNotification).toHaveBeenCalled();
  });

  it('An/aus mit altem Stand lässt die Uhrzeit stehen, die inzwischen vom anderen Gerät kam', async () => {
    const api = desktopApi();
    render(<App api={api} now={() => BASE} />);
    const section = await openSettings();
    await api.setReminderSettings({ allDayTime: '06:15' });
    fireEvent.click(within(section).getByRole('checkbox', { name: /Bei Fälligkeit/ }));
    await waitFor(() => expect(within(section).getByLabelText('Uhrzeit für ganztägige Aufgaben')).toHaveValue('06:15'));
    expect(await api.reminderSettings()).toEqual({ enabled: false, allDayTime: '06:15' });
  });

  it('Fehler beim Speichern und bei der Probemeldung werden gezeigt, die Uhrzeit springt zurück', async () => {
    const api = desktopApi();
    api.testNotification = async () => {
      throw new Error('kein Dienst');
    };
    render(<App api={api} now={() => BASE} />);
    const section = await openSettings();
    const time = within(section).getByLabelText('Uhrzeit für ganztägige Aufgaben');
    fireEvent.change(time, { target: { value: '' } });
    fireEvent.blur(time);
    expect(await within(section).findByText(/Ungültige Uhrzeit/)).toBeInTheDocument();
    expect(time).toHaveValue('09:00');
    fireEvent.click(within(section).getByRole('button', { name: 'Probemeldung' }));
    expect(await within(section).findByText(/kein Dienst/)).toBeInTheDocument();
  });

  it('Browser-Vorschau: kein Abschnitt, Attrappen lehnen ab', async () => {
    const api = createMemoryApi(() => BASE);
    expect(await api.reminderSettings()).toBeNull();
    await expect(api.setReminderSettings({ enabled: true, allDayTime: '09:00' })).rejects.toThrow(/Desktop-App/);
    await expect(api.testNotification()).rejects.toThrow(/Desktop-App/);
    render(<App api={api} now={() => BASE} />);
    fireEvent.keyDown(window, { key: ',', ctrlKey: true });
    await screen.findByRole('main', { name: 'Einstellungen' });
    expect(screen.queryByRole('region', { name: 'Erinnerungen' })).toBeNull();
  });
});
