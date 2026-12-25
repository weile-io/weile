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

  describe('die Uhrzeit ändert sich auf dem anderen Gerät', () => {
    const label = 'Uhrzeit für ganztägige Aufgaben';
    async function world() {
      const api = desktopApi();
      render(<App api={api} now={() => BASE} />);
      const time = within(await openSettings()).getByLabelText(label);
      const write = api.setReminderSettings;
      api.setReminderSettings = vi.fn((change) => write(change));
      const read = vi.spyOn(api, 'reminderSettings');
      const there = async (allDayTime: string) => {
        await write({ allDayTime });
        read.mockClear();
        await act(async () => api.emit('settings-changed'));
        expect(read).toHaveBeenCalledTimes(1);
      };
      return { api, time, there };
    }

    it('ein ruhendes Feld zeigt sie sofort, ohne etwas zu schreiben', async () => {
      const { api, time, there } = await world();
      await there('06:15');
      await waitFor(() => expect(time).toHaveValue('06:15'));
      fireEvent.focus(time);
      fireEvent.blur(time);
      expect(api.setReminderSettings).not.toHaveBeenCalled();
    });

    it('Getipptes bleibt stehen und gilt nach dem Verlassen', async () => {
      const { api, time, there } = await world();
      fireEvent.focus(time);
      fireEvent.change(time, { target: { value: '07:30' } });
      await there('06:15');
      expect(time).toHaveValue('07:30');
      fireEvent.blur(time);
      await waitFor(() => expect(api.setReminderSettings).toHaveBeenCalledWith({ allDayTime: '07:30' }));
      expect(time).toHaveValue('07:30');
    });

    it('ein betretenes, aber unverändertes Feld zeigt sie nach dem Verlassen', async () => {
      const { api, time, there } = await world();
      fireEvent.focus(time);
      await there('06:15');
      // Halb Getipptes meldet der Browser nicht: Solange der Zeiger darin steht, ändert sich nichts.
      expect(time).toHaveValue('09:00');
      fireEvent.blur(time);
      await waitFor(() => expect(time).toHaveValue('06:15'));
      expect(api.setReminderSettings).not.toHaveBeenCalled();
    });

    it('gleich wieder zurückgestellt, während noch gespeichert wird: Es gilt die letzte', async () => {
      const { api, time } = await world();
      const write = api.setReminderSettings;
      let saved = () => {};
      const held = new Promise<void>((ok) => (saved = ok));
      api.setReminderSettings = vi.fn(async (change) => {
        await held;
        return write(change);
      });
      const type = (value: string) => {
        fireEvent.focus(time);
        fireEvent.change(time, { target: { value } });
        fireEvent.blur(time);
      };
      type('07:30');
      type('09:00');
      await act(async () => saved());
      await waitFor(async () => expect(await api.reminderSettings()).toEqual({ enabled: true, allDayTime: '09:00' }));
      expect(vi.mocked(api.setReminderSettings).mock.calls).toEqual([[{ allDayTime: '07:30' }], [{ allDayTime: '09:00' }]]);
      await waitFor(() => expect(time).toHaveValue('09:00'));
    });

    it('eine ältere Antwort macht die eigene Uhrzeit nicht rückgängig', async () => {
      const { api, time } = await world();
      const old = await api.reminderSettings();
      let answer = () => {};
      api.reminderSettings = vi.fn(() => new Promise<ReminderSettings | null>((ok) => (answer = () => ok(old))));
      act(() => api.emit('settings-changed'));
      let saved = () => {};
      api.setReminderSettings = vi.fn((change) => new Promise<ReminderSettings>((ok) => (saved = () => ok({ ...old!, ...change }))));
      fireEvent.change(time, { target: { value: '07:30' } });
      fireEvent.blur(time);
      expect(time).toHaveValue('07:30');
      api.reminderSettings = vi.fn(async () => ({ enabled: true, allDayTime: '07:30' }));
      await act(async () => saved());
      await waitFor(() => expect(api.reminderSettings).toHaveBeenCalled());
      await act(async () => answer());
      expect(time).toHaveValue('07:30');
    });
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

  it('ein Fehler beim Lesen verschwindet mit dem nächsten, das gelingt; einer beim Speichern bleibt', async () => {
    const api = desktopApi();
    const read = api.reminderSettings;
    render(<App api={api} now={() => BASE} />);
    const section = await openSettings();
    api.reminderSettings = async () => {
      throw new Error('gerade gesperrt');
    };
    act(() => api.emit('settings-changed'));
    expect(await within(section).findByText(/gerade gesperrt/)).toBeInTheDocument();
    api.reminderSettings = read;
    act(() => api.emit('settings-changed'));
    await waitFor(() => expect(within(section).queryByText(/gerade gesperrt/)).toBeNull());

    const time = within(section).getByLabelText('Uhrzeit für ganztägige Aufgaben');
    fireEvent.change(time, { target: { value: '' } });
    fireEvent.blur(time);
    expect(await within(section).findByText(/Ungültige Uhrzeit/)).toBeInTheDocument();
    const again = vi.spyOn(api, 'reminderSettings');
    await act(async () => api.emit('settings-changed'));
    expect(again).toHaveBeenCalled();
    expect(within(section).getByText(/Ungültige Uhrzeit/)).toBeInTheDocument();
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
