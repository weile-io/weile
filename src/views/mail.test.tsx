import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { createMemoryApi } from '../api/memory';
import type { MailInboxInfo } from '../api/types';
import { MailSettings } from '../components/MailSettings';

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
