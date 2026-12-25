import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { App } from '../App';
import { createMemoryApi } from '../api/memory';
import type { MailInboxInfo } from '../api/types';
import { MailSettings } from '../components/MailSettings';
import { DocWindow } from '../DocWindow';
import { setLang } from '../i18n';

vi.mock('../editor/Editor', () => ({
  Editor: () => <div data-testid="editor" />,
}));

const field = (name: string) => screen.getByLabelText(name, { exact: false }) as HTMLInputElement;

async function fill(api = createMemoryApi()) {
  render(<MailSettings api={api} />);
  await screen.findByRole('region', { name: 'Mail-Eingang' });
  fireEvent.change(field('IMAP-Server'), { target: { value: ' IMAP.Example.org ' } });
  fireEvent.change(field('Benutzername'), { target: { value: 'notizen' } });
  fireEvent.change(field('Erlaubte Absender'), { target: { value: 'Ich@Example.org\npartner@example.net' } });
  return api;
}

describe('Mail-Eingang', () => {
  it('schaltet nur mit Passwort ein und behält es danach, ohne es anzuzeigen', async () => {
    const api = await fill();
    fireEvent.click(screen.getByRole('checkbox', { name: 'Mails abrufen' }));
    fireEvent.click(screen.getByRole('button', { name: 'Speichern' }));
    expect(await screen.findByText('Bitte das Passwort eingeben')).toBeInTheDocument();
    expect((await api.mailInboxInfo()).config.enabled).toBe(false);

    fireEvent.change(field('Passwort'), { target: { value: 'geheim' } });
    fireEvent.click(screen.getByRole('button', { name: 'Speichern' }));
    expect(await screen.findByText('Gespeichert. Weile ruft jetzt ab.')).toBeInTheDocument();
    const info = await api.mailInboxInfo();
    expect(info.config).toEqual({
      enabled: true,
      host: 'imap.example.org',
      port: 993,
      username: 'notizen',
      allowedSenders: ['ich@example.org', 'partner@example.net'],
    });
    expect(info.hasPassword).toBe(true);
    expect(field('Passwort').value).toBe('');
    expect(field('Passwort').placeholder).toMatch(/gespeichert/);
    expect(screen.getByRole('button', { name: 'Jetzt abrufen' })).toBeInTheDocument();
  });

  it('meldet ungültige Absender', async () => {
    await fill();
    fireEvent.change(field('Erlaubte Absender'), { target: { value: 'kein-at' } });
    fireEvent.click(screen.getByRole('button', { name: 'Speichern' }));
    expect(await screen.findByText(/kein-at/)).toBeInTheDocument();
  });

  it('testet die Verbindung mit den Eingaben, ohne zu speichern', async () => {
    const api = createMemoryApi();
    const spy = vi.spyOn(api, 'testMailInbox').mockResolvedValue(3);
    await fill(api);
    fireEvent.change(field('Passwort'), { target: { value: 'geheim' } });
    fireEvent.click(screen.getByRole('button', { name: 'Verbindung testen' }));
    expect(await screen.findByText('Verbindung klappt · 3 Mails im Posteingang')).toBeInTheDocument();
    expect(spy).toHaveBeenCalledWith(expect.objectContaining({ host: ' IMAP.Example.org ', allowedSenders: ['Ich@Example.org', 'partner@example.net'] }), 'geheim');
    expect((await api.mailInboxInfo()).config.host).toBe('');
  });

  it('zeigt Fehler und nicht importierte Mails des letzten Abrufs', async () => {
    const api = createMemoryApi();
    const info: MailInboxInfo = {
      config: { enabled: true, host: 'imap.example.org', port: 993, username: 'u', allowedSenders: ['ich@example.org'] },
      status: {
        checkedAt: new Date(2026, 11, 19, 10, 5).getTime(),
        error: 'Anmeldung abgelehnt',
        lastImported: 0,
        lastRejected: [{ sender: 'spam@evil.example', reason: 'Absender spam@evil.example nicht erlaubt' }],
      },
      hasPassword: true,
      keyringError: null,
      importedTotal: 4,
      importedFolder: 'Weile-Imported',
      rejectedFolder: 'Weile-Rejected',
      others: [],
    };
    vi.spyOn(api, 'mailInboxInfo').mockResolvedValue(info);
    const check = vi.spyOn(api, 'checkMailInbox').mockResolvedValue({ ...info, status: { ...info.status, error: '', lastImported: 2, lastRejected: [] } });
    render(<MailSettings api={api} />);
    expect(await screen.findByText('Letzter Abruf fehlgeschlagen: Anmeldung abgelehnt')).toBeInTheDocument();
    expect(screen.getByText(/spam@evil\.example – Absender/)).toBeInTheDocument();
    expect(screen.getByText('Bisher 4 Mails importiert')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Jetzt abrufen' }));
    await waitFor(() => expect(check).toHaveBeenCalled());
    expect(await screen.findByText(/· 2 neue Notizen/)).toBeInTheDocument();
    expect(screen.queryByText(/Nicht importiert/)).toBeNull();
  });

  it('entfernt Einstellungen und Passwort erst nach Rückfrage', async () => {
    const api = await fill();
    fireEvent.change(field('Passwort'), { target: { value: 'geheim' } });
    fireEvent.click(screen.getByRole('button', { name: 'Speichern' }));
    await screen.findByText('Gespeichert.');
    fireEvent.click(screen.getByRole('button', { name: 'Entfernen' }));
    fireEvent.click(screen.getByRole('button', { name: 'Wirklich entfernen' }));
    await waitFor(() => expect(field('IMAP-Server').value).toBe(''));
    const info = await api.mailInboxInfo();
    expect(info.hasPassword).toBe(false);
    expect(info.config.allowedSenders).toEqual([]);
  });
});

describe('Mail-Eingang auf mehreren Geräten', () => {
  const PC = { deviceId: 'a', name: 'PC' };
  const MAC = { deviceId: 'b', name: 'MacBook' };
  const CONFIG = { enabled: true, host: 'imap.example.org', port: 993, username: 'notizen', allowedSenders: ['ich@example.org'] };
  const box = () => screen.getByRole('checkbox', { name: 'Mails abrufen' });
  const press = (name: string) => fireEvent.click(screen.getByRole('button', { name }));
  const dialog = () => screen.queryByRole('dialog');
  const WHEN_CONNECTED = 'Wird dort ausgeschaltet, sobald es verbunden ist.';

  /** Schon eingerichtet; `enabled`: auch eingeschaltet. */
  async function stored(enabled: boolean, others = [PC]) {
    const api = createMemoryApi();
    await api.saveMailInbox({ ...CONFIG, enabled }, 'geheim');
    api.putMailOthers(others);
    return api;
  }
  async function shown(api: ReturnType<typeof createMemoryApi>) {
    const save = vi.spyOn(api, 'saveMailInbox');
    render(<MailSettings api={api} />);
    await screen.findByRole('region', { name: 'Mail-Eingang' });
    return save;
  }
  /** Füllt alles aus, schaltet ein und speichert. */
  async function switchOn(api: ReturnType<typeof createMemoryApi>) {
    const save = await shown(api);
    fireEvent.change(field('Benutzername'), { target: { value: 'neu' } });
    fireEvent.change(field('Passwort'), { target: { value: 'anderes' } });
    fireEvent.click(box());
    press('Speichern');
    return save;
  }

  afterEach(() => setLang('de'));

  it('fragt beim Einschalten nach, und „Dort ausschalten“ übernimmt', async () => {
    const api = await stored(false);
    const save = await switchOn(api);
    const ask = await screen.findByRole('dialog', { name: 'Mail-Eingang' });
    expect(ask).toHaveAccessibleDescription('„PC“ holt schon Mails ab. Soll dieses Gerät das übernehmen?');
    expect(within(ask).getByRole('button', { name: 'Auf beiden lassen' })).toHaveAccessibleDescription(
      'Nur für verschiedene Postfächer: Bei demselben kann eine Mail zweimal als Notiz ankommen.',
    );
    expect(save).not.toHaveBeenCalled();
    press('Dort ausschalten');
    expect(await screen.findByText(WHEN_CONNECTED)).toBeInTheDocument();
    expect(dialog()).toBeNull();
    expect(save.mock.calls).toEqual([[{ ...CONFIG, username: 'neu' }, 'anderes', ['a'], false]]);
    expect(await api.mailInboxInfo()).toMatchObject({ config: { enabled: true, username: 'neu' }, others: [] });
    expect(box()).toBeChecked();
    // Dort wieder eingeschaltet: Der Satz stimmt nicht mehr.
    act(() => api.putMailOthers([PC]));
    expect(await screen.findByText('„PC“ holt auch Mails ab.')).toBeInTheDocument();
    expect(screen.queryByText(WHEN_CONNECTED)).toBeNull();
  });

  it.each([
    ['Auf beiden lassen', [PC], '„PC“ holt schon Mails ab. Soll dieses Gerät das übernehmen?'],
    ['Auf allen lassen', [PC, MAC], '„PC“ und „MacBook“ holen schon Mails ab. Soll dieses Gerät das übernehmen?'],
  ])('„%s“ schaltet nur hier ein; danach wird nicht mehr gefragt', async (keep, others, question) => {
    const api = await stored(false, others);
    const save = await switchOn(api);
    expect(await screen.findByText(question)).toBeInTheDocument();
    press(keep);
    expect(await screen.findByText('Gespeichert. Weile ruft jetzt ab.')).toBeInTheDocument();
    expect(save.mock.calls).toEqual([[{ ...CONFIG, username: 'neu' }, 'anderes', [], false]]);
    expect(screen.queryByText(WHEN_CONNECTED)).toBeNull();
    fireEvent.change(field('Erlaubte Absender'), { target: { value: 'andere@example.org' } });
    press('Speichern');
    await waitFor(() => expect(save).toHaveBeenCalledTimes(2));
    expect(dialog()).toBeNull();
    expect((await api.mailInboxInfo()).others).toEqual(others);
  });

  it('bei mehreren schaltet „Dort ausschalten“ alle aus', async () => {
    const api = await stored(false, [PC, MAC, { deviceId: 'c', name: 'Laptop' }, { deviceId: 'd', name: 'Büro' }]);
    const save = await switchOn(api);
    expect(await screen.findByText(/^„PC“, „MacBook“, „Laptop“ und „Büro“ holen schon Mails ab\./)).toBeInTheDocument();
    press('Dort ausschalten');
    expect(await screen.findByText('Wird dort ausgeschaltet, sobald die Geräte verbunden sind.')).toBeInTheDocument();
    expect(save.mock.calls[0][2]).toEqual(['a', 'b', 'c', 'd']);
  });

  it.each([
    ['Abbrechen', () => press('Abbrechen')],
    ['Schließen', () => press('Schließen')],
    ['Escape', () => fireEvent.keyDown(screen.getByRole('dialog'), { key: 'Escape' })],
  ])('%s ändert nichts und behält alle Eingaben', async (_, leave) => {
    const api = await stored(false);
    const save = await switchOn(api);
    await screen.findByRole('dialog');
    leave();
    expect(dialog()).toBeNull();
    expect(save).not.toHaveBeenCalled();
    expect((await api.mailInboxInfo()).config).toEqual({ ...CONFIG, enabled: false });
    expect([field('Benutzername').value, field('Passwort').value]).toEqual(['neu', 'anderes']);
    expect(box()).toBeChecked();
    press('Speichern');
    expect(await screen.findByRole('dialog')).toBeInTheDocument();
  });

  it('ohne Gegenstelle, beim Ausschalten und beim bloßen Speichern gibt es keine Frage', async () => {
    const api = await stored(false, []);
    const save = await switchOn(api);
    expect(await screen.findByText('Gespeichert. Weile ruft jetzt ab.')).toBeInTheDocument();
    act(() => api.putMailOthers([PC]));
    for (const off of [false, true]) {
      if (off) fireEvent.click(box());
      press('Speichern');
      await waitFor(() => expect(save).toHaveBeenCalledTimes(off ? 3 : 2));
      await screen.findByText(/^Gespeichert\./);
      expect(dialog()).toBeNull();
    }
    expect(save.mock.calls.map((c) => c[2])).toEqual([[], [], []]);
  });

  it('fragt nach dem Stand von jetzt, nicht von vorhin', async () => {
    for (const [before, after] of [[[], [MAC]], [[PC], []], [[PC], [MAC]]]) {
      const api = await stored(false, before);
      api.onSettingsChanged = () => () => {}; // noch nicht gemeldet
      const save = await shown(api);
      api.putMailOthers(after);
      fireEvent.click(box());
      press('Speichern');
      if (after.length) {
        expect(await screen.findByText(/^„MacBook“ holt schon Mails ab\./)).toBeInTheDocument();
        press('Dort ausschalten');
      }
      await waitFor(() => expect(save.mock.calls.map((c) => c[2])).toEqual([after.map((o) => o.deviceId)]));
      await screen.findByText('Gespeichert. Weile ruft jetzt ab.');
      cleanup();
    }
  });

  it('scheitert das Speichern nach der Antwort, bleiben alle Eingaben', async () => {
    const api = await stored(false);
    const save = await switchOn(api);
    await screen.findByRole('dialog');
    save.mockRejectedValueOnce('kaputt');
    press('Dort ausschalten');
    expect(await screen.findByText('kaputt')).toBeInTheDocument();
    expect(dialog()).toBeNull();
    expect(screen.queryByText(WHEN_CONNECTED)).toBeNull();
    expect([field('Benutzername').value, field('Passwort').value]).toEqual(['neu', 'anderes']);
    expect(box()).toBeChecked();
  });

  it('beide an: Hinweis je Gerät; „Dort ausschalten“ speichert nichts von den Eingaben', async () => {
    const api = await stored(true, []);
    const save = await shown(api);
    expect(screen.queryByText(/auch Mails ab/)).toBeNull();
    act(() => api.putMailOthers([PC, MAC]));
    expect(await screen.findByText('„MacBook“ holt auch Mails ab.')).toBeInTheDocument();
    fireEvent.change(field('Benutzername'), { target: { value: 'halb' } });
    fireEvent.change(field('Passwort'), { target: { value: 'fertig' } });
    const off = screen.getAllByRole('button', { name: 'Dort ausschalten' });
    expect(off.map((b) => b.getAttribute('aria-describedby') && document.getElementById(b.getAttribute('aria-describedby')!)?.textContent)).toEqual([
      '„PC“ holt auch Mails ab.',
      '„MacBook“ holt auch Mails ab.',
    ]);
    off[0].focus();
    fireEvent.click(off[0]);
    const done = await screen.findByText(`„PC“: ${WHEN_CONNECTED}`);
    expect(done).toHaveFocus(); // den Knopf gibt es nicht mehr
    expect(dialog()).toBeNull();
    expect(save.mock.calls).toEqual([[CONFIG, null, ['a'], true]]);
    expect(screen.queryByText('„PC“ holt auch Mails ab.')).toBeNull();
    expect(screen.getByText('„MacBook“ holt auch Mails ab.')).toBeInTheDocument();
    expect([field('Benutzername').value, field('Passwort').value]).toEqual(['halb', 'fertig']);
  });

  it('der Hinweis steht nur da, solange dieses Gerät abholt, und schaltet es nicht ein', async () => {
    const api = await stored(true);
    api.onMailInboxChanged = () => () => {}; // noch nicht gemeldet
    const save = await shown(api);
    expect(screen.getByText('„PC“ holt auch Mails ab.')).toBeInTheDocument();
    api.turnMailOff('PC');
    press('Dort ausschalten');
    await waitFor(() => expect(box()).not.toBeChecked());
    expect(screen.queryByText('„PC“ holt auch Mails ab.')).toBeNull();
    expect(screen.queryByText(WHEN_CONNECTED)).toBeNull();
    expect(save).not.toHaveBeenCalled();
  });

  it('anderswo ausgeschaltet: Der Haken folgt, andere Eingaben bleiben, Speichern schaltet nicht wieder ein', async () => {
    const api = await stored(true);
    const save = await shown(api);
    fireEvent.change(field('Erlaubte Absender'), { target: { value: 'neu@example.org' } });
    fireEvent.change(field('Passwort'), { target: { value: 'anderes' } });
    act(() => api.turnMailOff('PC'));
    await waitFor(() => expect(box()).not.toBeChecked());
    expect([field('Erlaubte Absender').value, field('Passwort').value]).toEqual(['neu@example.org', 'anderes']);
    press('Speichern');
    expect(await screen.findByText('Gespeichert.')).toBeInTheDocument();
    expect(dialog()).toBeNull();
    expect(save.mock.calls).toEqual([[{ ...CONFIG, enabled: false, allowedSenders: ['neu@example.org'] }, 'anderes', [], false]]);
  });

  it('anderswo ausgeschaltet, hier noch nicht gemeldet: Speichern schaltet nicht wieder ein, auch ohne Gegenstelle', async () => {
    const api = await stored(true, []);
    api.onMailInboxChanged = () => () => {};
    const save = await shown(api);
    api.turnMailOff('PC');
    expect(box()).toBeChecked();
    press('Speichern');
    expect(await screen.findByText('Gespeichert.')).toBeInTheDocument();
    expect(save.mock.calls[0][0].enabled).toBe(false);
    expect(box()).not.toBeChecked();
  });

  it('selbst aus- und wieder angehakt ist keine eigene Wahl; danach neu angehakt schon', async () => {
    const api = await stored(true);
    await shown(api);
    fireEvent.click(box());
    fireEvent.click(box());
    expect(box()).toBeChecked();
    act(() => api.turnMailOff('PC'));
    await waitFor(() => expect(box()).not.toBeChecked());
    fireEvent.click(box());
    press('Speichern');
    expect(await screen.findByRole('dialog')).toBeInTheDocument();
  });

  it('blieb er beim Speichern aus, behauptet nichts, dass abgerufen wird', async () => {
    const api = await stored(true);
    const save = await shown(api);
    save.mockImplementationOnce(async () => {
      api.turnMailOff('PC');
      return api.mailInboxInfo();
    });
    press('Speichern');
    expect(await screen.findByText('Gespeichert.')).toBeInTheDocument();
    expect(box()).not.toBeChecked();
  });

  it('„Jetzt abrufen“ zeigt auch, was keinen Status hinterlässt', async () => {
    const api = await stored(true, []);
    api.checkMailInbox = () => Promise.reject('Datenbank gesperrt');
    await shown(api);
    press('Jetzt abrufen');
    expect(await screen.findByText('Datenbank gesperrt')).toBeInTheDocument();
  });

  it('zwischen dem Nachsehen und dem Speichern ausgeschaltet: bleibt aus, alles andere ist gespeichert', async () => {
    const api = await stored(true);
    const save = await shown(api);
    fireEvent.change(field('Erlaubte Absender'), { target: { value: 'neu@example.org' } });
    const read = api.mailInboxInfo;
    api.mailInboxInfo = async () => {
      const now = await read();
      if (now.config.enabled) api.turnMailOff('PC');
      return now;
    };
    press('Speichern');
    expect(await screen.findByText('Gespeichert.')).toBeInTheDocument();
    expect(save.mock.calls[0][0].enabled).toBe(true);
    expect((await read()).config).toEqual({ ...CONFIG, enabled: false, allowedSenders: ['neu@example.org'] });
    expect(box()).not.toBeChecked();
    expect(dialog()).toBeNull();
  });

  it.each([
    ['de', 'Gespeichert. Weile ruft jetzt ab.', 'Nur das alte Passwort ließ sich nicht aus dem Schlüsselbund entfernen: klemmt', WHEN_CONNECTED],
    ['en', 'Saved. Weile is checking for mail now.', 'Only the old password could not be removed from the keychain: klemmt', 'Will be turned off there once it is connected.'],
  ] as const)('gespeichert, nur das alte Passwort ließ sich nicht löschen (%s)', async (lang, saved, left, whenConnected) => {
    const api = await stored(false);
    const save = await switchOn(api);
    const real = api.saveMailInbox;
    save.mockImplementation(async (...args) => {
      save.mockRestore();
      return { ...(await real(...args)), oldPasswordError: 'klemmt' };
    });
    await screen.findByRole('dialog');
    act(() => setLang(lang));
    press('Dort ausschalten');
    expect(await screen.findByText(saved)).toBeInTheDocument();
    expect(screen.getByText(left)).toBeInTheDocument();
    expect(screen.getByText(whenConnected)).toBeInTheDocument();
    expect([screen.getByDisplayValue('neu'), document.querySelector<HTMLInputElement>('[type=password]')!.value]).toEqual([expect.anything(), '']);
  });

  it('entfernt, nur das Passwort ließ sich nicht löschen: Das steht da, die Felder sind leer', async () => {
    const api = await stored(true, []);
    await shown(api);
    const remove = api.removeMailInbox;
    api.removeMailInbox = async () => ({ ...(await remove()), oldPasswordError: 'klemmt' });
    press('Entfernen');
    press('Wirklich entfernen');
    expect(await screen.findByText('Entfernt, aber das Passwort ließ sich nicht aus dem Schlüsselbund löschen: klemmt')).toBeInTheDocument();
    expect(field('IMAP-Server').value).toBe('');
    expect(box()).not.toBeChecked();
  });

  it('während des Speicherns ist nichts zu ändern, und der Fokus bleibt', async () => {
    const api = await stored(true, []);
    const save = await shown(api);
    let go = () => {};
    save.mockImplementationOnce(async (config) => {
      await new Promise<void>((done) => (go = done));
      return { ...(await api.mailInboxInfo()), config };
    });
    const names = ['IMAP-Server', 'IMAP-Port', 'Benutzername', 'Passwort', 'Erlaubte Absender'];
    const locked = () => names.map((n) => field(n).readOnly);
    fireEvent.change(field('Benutzername'), { target: { value: 'neu' } });
    field('Benutzername').focus();
    fireEvent.submit(field('Benutzername').form!);
    expect(locked()).toEqual(names.map(() => true));
    fireEvent.click(box());
    expect(box()).toBeChecked();
    await waitFor(() => expect(save).toHaveBeenCalled());
    expect(locked()).toEqual(names.map(() => true));
    expect(field('Benutzername')).toHaveFocus();
    await act(async () => go());
    expect(await screen.findByText('Gespeichert. Weile ruft jetzt ab.')).toBeInTheDocument();
    expect(locked()).toEqual(names.map(() => false));
    expect(field('Benutzername')).toHaveFocus();
    expect(field('Benutzername').value).toBe('neu');
  });

  it('auf Englisch', async () => {
    setLang('en');
    const api = await stored(false, [PC, MAC, { deviceId: 'c', name: 'Laptop' }]);
    render(<MailSettings api={api} />);
    fireEvent.click(await screen.findByRole('checkbox', { name: 'Check for mail' }));
    press('Save');
    expect(await screen.findByText('“PC”, “MacBook” and “Laptop” are already checking for mail. Should this device take over?')).toBeInTheDocument();
    press('Keep on all');
    expect(await screen.findByText('“PC” is also checking for mail.')).toBeInTheDocument();
  });

  describe('Meldung in der App', () => {
    const TEXT = 'Der Mail-Eingang ist hier jetzt aus: Er läuft auf einem anderen Gerät.';
    const nav = (name: string) => within(screen.getByRole('navigation', { name: 'Bereiche' })).getByRole('button', { name });

    it('steht in jeder Ansicht, einmal, und führt zum Mail-Eingang', async () => {
      const api = await stored(true);
      render(<App api={api} />);
      fireEvent.click(nav('Aufgaben'));
      act(() => api.turnMailOff('PC'));
      expect(await screen.findAllByText(TEXT)).toHaveLength(1);
      fireEvent.click(nav('Personen'));
      expect(screen.getByText(TEXT)).toBeInTheDocument();
      press('Einstellungen');
      expect(await screen.findByRole('heading', { name: 'Mail-Eingang' })).toHaveFocus();
      expect(screen.queryByText(TEXT)).toBeNull();
      expect(await screen.findByRole('checkbox', { name: 'Mails abrufen' })).not.toBeChecked();
    });

    it('sind die Einstellungen schon offen, bleiben Eingaben stehen', async () => {
      const api = await stored(true);
      render(<App api={api} />);
      fireEvent.keyDown(window, { key: ',', ctrlKey: true });
      await screen.findByRole('checkbox', { name: 'Mails abrufen' });
      fireEvent.change(field('Benutzername'), { target: { value: 'halb' } });
      act(() => api.turnMailOff('PC'));
      await screen.findByText(TEXT);
      press('Einstellungen');
      expect(screen.getByRole('heading', { name: 'Mail-Eingang' })).toHaveFocus();
      expect(screen.queryByText(TEXT)).toBeNull();
      expect(field('Benutzername').value).toBe('halb');
    });

    it('kam die Meldung, bevor das Fenster zuhörte, steht sie nach dem Start da, und nur einmal', async () => {
      const api = await stored(true);
      api.turnMailOff('PC');
      const { unmount } = render(<App api={api} />);
      await screen.findByText(TEXT);
      unmount();
      render(<App api={api} />);
      await screen.findByRole('navigation', { name: 'Bereiche' });
      await act(async () => {});
      expect(screen.queryByText(TEXT)).toBeNull();
    });

    it('geht, sobald hier wieder abgeholt wird, und lässt sich schließen', async () => {
      const api = await stored(true);
      render(<App api={api} />);
      act(() => api.turnMailOff('PC'));
      await screen.findByText(TEXT);
      await act(() => api.saveMailInbox(CONFIG, null));
      await waitFor(() => expect(screen.queryByText(TEXT)).toBeNull());
      act(() => api.turnMailOff('PC'));
      await screen.findByText(TEXT);
      press('Hinweis schließen');
      expect(screen.queryByText(TEXT)).toBeNull();
    });

    it('fehlt im Notizfenster', async () => {
      const api = await stored(true);
      const { id } = await api.createDocument('Europe/Berlin');
      const told = vi.fn();
      api.onSyncNotice(told);
      render(<DocWindow api={api} id={id} onClose={() => {}} onCloseRequested={() => () => {}} />);
      await screen.findByTestId('editor');
      act(() => api.turnMailOff('PC'));
      expect(told).toHaveBeenCalled();
      expect(screen.queryByText(TEXT)).toBeNull();
    });

    it.each([
      ['wäre zu fragen', 'Ein anderes Gerät holt schon Mails ab.'],
      ['scheitert das Lesen', 'klemmt'],
    ])('Einstellungen beim Speichern verlassen, und dann %s: Es wird gesagt, nicht verschluckt', async (_, why) => {
      const api = await stored(false);
      const save = vi.spyOn(api, 'saveMailInbox');
      render(<App api={api} />);
      fireEvent.keyDown(window, { key: ',', ctrlKey: true });
      fireEvent.click(await screen.findByRole('checkbox', { name: 'Mails abrufen' }));
      const read = api.mailInboxInfo;
      let go = () => {};
      api.mailInboxInfo = async () => {
        await new Promise<void>((done) => (go = done));
        if (why === 'klemmt') throw why;
        return read();
      };
      press('Speichern');
      fireEvent.click(nav('Aufgaben'));
      await act(async () => go());
      expect(await screen.findByText(`Der Mail-Eingang wurde nicht gespeichert: ${why}`)).toBeInTheDocument();
      expect(save).not.toHaveBeenCalled();
      expect(dialog()).toBeNull();
    });

    /** Hält diesen Befehl auf, bis `go` ihn weiterlaufen lässt. */
    function hold(api: ReturnType<typeof createMemoryApi>, name: 'saveMailInbox' | 'removeMailInbox', result: (real: () => Promise<MailInboxInfo>) => Promise<MailInboxInfo>) {
      const real = api[name].bind(api) as (...args: unknown[]) => Promise<MailInboxInfo>;
      let go = () => {};
      const spy = vi.spyOn(api, name).mockImplementation(async (...args: unknown[]) => {
        await new Promise<void>((done) => (go = done));
        return result(() => real(...args));
      });
      return { spy, go: () => go() };
    }
    const fails = () => Promise.reject('klemmt');
    const leavesPassword = async (real: () => Promise<MailInboxInfo>) => ({ ...(await real()), oldPasswordError: 'klemmt' });
    const remove = () => {
      press('Entfernen');
      press('Wirklich entfernen');
    };

    it.each([
      ['Speichern ohne Haken', true, () => (fireEvent.click(screen.getByRole('checkbox', { name: 'Mails abrufen' })), press('Speichern')), 'saveMailInbox', fails, 'Der Mail-Eingang wurde nicht gespeichert: klemmt'],
      ['Speichern, ohne etwas zu ändern', true, () => press('Speichern'), 'saveMailInbox', fails, 'Der Mail-Eingang wurde nicht gespeichert: klemmt'],
      ['Speichern nach der Rückfrage', false, async () => {
        fireEvent.click(screen.getByRole('checkbox', { name: 'Mails abrufen' }));
        press('Speichern');
        await screen.findByRole('dialog');
        press('Dort ausschalten');
      }, 'saveMailInbox', fails, 'Der Mail-Eingang wurde nicht gespeichert: klemmt'],
      ['Ausschalten auf dem anderen Gerät', true, () => press('Dort ausschalten'), 'saveMailInbox', fails, 'Der Mail-Eingang auf „PC“ wurde nicht ausgeschaltet: klemmt'],
      ['Entfernen', false, remove, 'removeMailInbox', fails, 'Der Mail-Eingang wurde nicht entfernt: klemmt'],
      ['altes Passwort nach dem Speichern', true, () => press('Speichern'), 'saveMailInbox', leavesPassword, 'Der Mail-Eingang ist gespeichert. Nur das alte Passwort ließ sich nicht aus dem Schlüsselbund entfernen: klemmt'],
      ['altes Passwort nach dem Entfernen', false, remove, 'removeMailInbox', leavesPassword, 'Der Mail-Eingang ist entfernt, aber das Passwort ließ sich nicht aus dem Schlüsselbund löschen: klemmt'],
    ] as const)('Einstellungen verlassen, bevor das Ergebnis da ist: %s', async (_, enabled, doIt, name, result, text) => {
      const api = await stored(enabled);
      const { spy, go } = hold(api, name, result);
      render(<App api={api} />);
      fireEvent.keyDown(window, { key: ',', ctrlKey: true });
      await screen.findByRole('checkbox', { name: 'Mails abrufen' });
      await doIt();
      await waitFor(() => expect(spy).toHaveBeenCalled());
      fireEvent.click(nav('Aufgaben'));
      await act(async () => go());
      expect(await screen.findByText(text)).toBeInTheDocument();
    });

    it('bleiben die Einstellungen offen, steht das Ergebnis nur dort', async () => {
      const api = await stored(true);
      vi.spyOn(api, 'saveMailInbox').mockRejectedValue('klemmt');
      render(<App api={api} />);
      fireEvent.keyDown(window, { key: ',', ctrlKey: true });
      await screen.findByRole('checkbox', { name: 'Mails abrufen' });
      press('Speichern');
      expect(await screen.findByText('klemmt')).toBeInTheDocument();
      expect(screen.queryByText(/wurde nicht gespeichert/)).toBeNull();
    });

    it('unter der Rückfrage ist nichts zu bedienen', async () => {
      const api = await stored(false);
      const { container } = render(<App api={api} />);
      fireEvent.keyDown(window, { key: ',', ctrlKey: true });
      fireEvent.click(await screen.findByRole('checkbox', { name: 'Mails abrufen' }));
      press('Speichern');
      const ask = await screen.findByRole('dialog');
      expect(container.querySelector('.wl-app')).toHaveAttribute('inert');
      fireEvent.keyDown(window, { key: 'k', ctrlKey: true });
      expect(screen.getAllByRole('dialog')).toEqual([ask]);
      fireEvent.keyDown(ask, { key: 'Escape' });
      expect(dialog()).toBeNull();
      expect(container.querySelector('.wl-app')).not.toHaveAttribute('inert');
      expect(screen.getByRole('checkbox', { name: 'Mails abrufen' })).toBeChecked(); // immer noch die Einstellungen
    });
  });
});
