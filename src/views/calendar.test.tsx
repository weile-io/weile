import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { createMemoryApi } from '../api/memory';
import type { CalendarEvent } from '../api/types';
import { App } from '../App';
import { maskUrl } from '../components/CalendarSettings';
import { TIMELINE_EVENTS_SETTING } from '../lib/calendar';
import { emptyPerson } from '../lib/people';

vi.mock('../editor/Editor', () => ({ Editor: () => <div data-testid="editor" /> }));

const H = 3_600_000;
const BASE = new Date(2026, 11, 17, 8, 0).getTime();

type Ev = Omit<CalendarEvent, 'calendarId' | 'calendarName' | 'noteId'>;
const ev = (uid: string, startAt: number, extra: Partial<Ev> = {}): Ev => ({
  uid,
  instance: 0,
  startAt,
  endAt: startAt + H,
  allDay: false,
  tz: 'Europe/Berlin',
  summary: uid,
  location: '',
  description: '',
  attendees: [],
  ...extra,
});

async function world() {
  const api = createMemoryApi(() => BASE);
  const anna = await api.createPerson({ ...emptyPerson(), firstName: 'Anna', lastName: 'Berger', emails: [{ label: 'Arbeit', value: 'anna@example.org' }] });
  const doc = (await api.createDocument('Europe/Berlin', BASE - H)).id;
  await api.setTitle(doc, 'Vorbereitung');
  api.putCalendar('Arbeit', [
    ev('Jour fixe', BASE + 2 * H, {
      location: 'Raum 2',
      attendees: [
        { name: 'Anna Berger', email: 'anna@example.org' },
        { name: 'Max Muster', email: 'max@example.org' },
        { name: 'Ich', email: 'ich@example.org' },
      ],
    }),
    ev('Zu weit voraus', BASE + 10 * 24 * H),
  ]);
  return { api, anna, doc };
}

describe('Kalender-Abos', () => {
  it('Timeline zeigt Termine blass; der Schalter blendet sie aus und merkt es sich', async () => {
    const { api } = await world();
    render(<App api={api} now={() => BASE} />);
    const entry = await screen.findByRole('button', { name: /Jour fixe/ });
    expect(entry).toHaveClass('wl-entry--event');
    expect(entry).toHaveTextContent('Raum 2 · 3 Teilnehmer');
    // Nur bis 7 Tage voraus.
    expect(screen.queryByText('Zu weit voraus')).toBeNull();
    fireEvent.click(screen.getByRole('checkbox', { name: 'Termine zeigen' }));
    await waitFor(() => expect(screen.queryByRole('button', { name: /Jour fixe/ })).toBeNull());
    expect(await api.getSetting(TIMELINE_EVENTS_SETTING)).toBe(false);
  });

  it('Klick auf einen Termin legt eine Notiz mit Erwähnungen an; angekreuzte Unbekannte werden Personen', async () => {
    const { api, anna } = await world();
    render(<App api={api} now={() => BASE} />);
    fireEvent.click(await screen.findByRole('button', { name: /Jour fixe/ }));
    const dialog = await screen.findByRole('dialog', { name: 'Jour fixe' });
    const known = await within(dialog).findByRole('checkbox', { name: /Anna Berger/ });
    expect(known).toBeChecked();
    const max = within(dialog).getByRole('checkbox', { name: /Max Muster/ });
    expect(max).not.toBeChecked();
    expect(within(dialog).getByRole('checkbox', { name: /Ich/ })).not.toBeChecked();
    fireEvent.click(max);
    fireEvent.click(within(dialog).getByRole('button', { name: 'Notiz anlegen' }));

    expect(await screen.findByDisplayValue('Jour fixe')).toBeInTheDocument();
    const notes = await api.listDocuments();
    const note = notes.find((d) => d.title === 'Jour fixe')!;
    expect(note.anchorAt).toBe(BASE + 2 * H);
    const people = await api.listPeople();
    const created = people.find((p) => p.displayName === 'Max Muster')!;
    expect(created.emails).toEqual([{ label: 'Arbeit', value: 'max@example.org' }]);
    expect(people.some((p) => p.displayName === 'Ich')).toBe(false);
    expect((await api.documentPeople(note.id)).map((m) => m.person.id).sort()).toEqual([anna.id, created.id].sort());
    const [event] = await api.calendarEvents(BASE, BASE + 3 * H);
    expect(event.noteId).toBe(note.id);
    // Seitenleiste der Notiz: ihr Termin.
    const side = await screen.findByRole('complementary', { name: 'Kontext' });
    expect(await within(side).findByText('Termin dieser Notiz', { exact: false })).toBeInTheDocument();
  });

  it('Seitenleiste einer nahen Notiz bietet „Notiz anlegen“ an', async () => {
    const { api } = await world();
    render(<App api={api} now={() => BASE} />);
    fireEvent.click(await screen.findByRole('button', { name: /Vorbereitung/ }));
    const side = await screen.findByRole('complementary', { name: 'Kontext' });
    const card = (await within(side).findByText('Jour fixe')).closest('li')!;
    fireEvent.click(within(card).getByRole('button', { name: 'Notiz anlegen' }));
    expect(await screen.findByRole('dialog', { name: 'Jour fixe' })).toBeInTheDocument();
  });

  it('Einstellungen: Abo mit gekürzter Adresse, umbenennen, entfernen mit Rückfrage; Hinzufügen meldet Fehler', async () => {
    const { api } = await world();
    render(<App api={api} now={() => BASE} />);
    await screen.findByRole('button', { name: /Jour fixe/ });
    fireEvent.keyDown(window, { key: ',', ctrlKey: true });
    const section = await screen.findByRole('region', { name: 'Kalender-Abos' });
    expect(await within(section).findByText('Arbeit')).toBeInTheDocument();
    expect(within(section).getByText('https://example.org/…')).toBeInTheDocument();
    expect(within(section).getByText(/2 Termine/)).toBeInTheDocument();

    fireEvent.click(within(section).getByRole('button', { name: 'Umbenennen' }));
    const input = within(section).getByRole('textbox', { name: 'Name des Kalenders' });
    fireEvent.change(input, { target: { value: 'Büro' } });
    fireEvent.keyDown(input, { key: 'Enter' });
    expect(await within(section).findByText('Büro')).toBeInTheDocument();

    fireEvent.change(within(section).getByRole('textbox', { name: 'ICS-Adresse' }), { target: { value: 'https://example.org/b.ics' } });
    fireEvent.click(within(section).getByRole('button', { name: 'Kalender hinzufügen' }));
    expect(await within(section).findByText(/nur in der Desktop-App/)).toBeInTheDocument();

    fireEvent.click(within(section).getByRole('button', { name: 'Entfernen' }));
    fireEvent.click(within(section).getByRole('button', { name: 'Wirklich entfernen' }));
    await waitFor(() => expect(within(section).queryByText('Büro')).toBeNull());
    expect(await api.calendarEvents(0, Number.MAX_SAFE_INTEGER)).toEqual([]);
  });

  it('eigene Adressen: mehrere eintragen, im Dialog ausgelassen, „Das bin ich“ merkt weitere', async () => {
    const { api } = await world();
    render(<App api={api} now={() => BASE} />);
    await screen.findByRole('button', { name: /Jour fixe/ });
    fireEvent.keyDown(window, { key: ',', ctrlKey: true });
    const section = await screen.findByRole('region', { name: 'Kalender-Abos' });
    const input = await within(section).findByRole('textbox', { name: 'E-Mail-Adresse' });
    fireEvent.change(input, { target: { value: 'kaputt' } });
    fireEvent.click(within(section).getByRole('button', { name: 'Hinzufügen' }));
    expect(await within(section).findByText('Keine E-Mail-Adresse: kaputt')).toBeInTheDocument();
    fireEvent.change(input, { target: { value: 'Ich@Example.org; privat@example.net' } });
    fireEvent.click(within(section).getByRole('button', { name: 'Hinzufügen' }));
    expect(await within(section).findByText('ich@example.org')).toBeInTheDocument();
    expect(within(section).getByText('privat@example.net')).toBeInTheDocument();
    fireEvent.click(within(section).getByRole('button', { name: 'privat@example.net entfernen' }));
    await waitFor(async () => expect((await api.sharedSettings()).myEmails).toEqual(['ich@example.org']));
    expect(input).toHaveValue('');

    // Zurück zur Timeline: „Ich“ zählt nicht mit, taucht im Dialog nicht auf.
    fireEvent.click(screen.getByRole('button', { name: 'Timeline' }));
    const entry = await screen.findByRole('button', { name: /Jour fixe/ });
    await waitFor(() => expect(entry).toHaveTextContent('Raum 2 · 2 Teilnehmer'));
    fireEvent.click(entry);
    const dialog = await screen.findByRole('dialog', { name: 'Jour fixe' });
    await within(dialog).findByRole('checkbox', { name: /Anna Berger/ });
    expect(within(dialog).queryByRole('checkbox', { name: /Ich/ })).toBeNull();
    // Bekannte Personen haben kein „Das bin ich“.
    expect(within(dialog).queryByRole('button', { name: 'anna@example.org ist meine Adresse' })).toBeNull();
    fireEvent.click(within(dialog).getByRole('button', { name: 'max@example.org ist meine Adresse' }));
    expect(within(dialog).queryByRole('checkbox', { name: /Max Muster/ })).toBeNull();
    await waitFor(async () => expect((await api.sharedSettings()).myEmails).toEqual(['ich@example.org', 'max@example.org']));
  });

  it('„Das bin ich“ gibt es nur bei einer Adresse, die eine sein kann', async () => {
    const { api } = await world();
    api.putCalendar('Räume', [ev('Umzug', BASE + H, { attendees: [{ name: 'Raum 2', email: 'raum-2' }, { name: 'Max', email: 'max@example.org' }] })]);
    render(<App api={api} now={() => BASE} />);
    fireEvent.click(await screen.findByRole('button', { name: /Umzug/ }));
    const dialog = await screen.findByRole('dialog', { name: 'Umzug' });
    expect(await within(dialog).findByRole('checkbox', { name: /Raum 2/ })).toBeInTheDocument();
    expect(within(dialog).getAllByRole('button', { name: /ist meine Adresse/ })).toHaveLength(1);
    expect(within(dialog).getByRole('button', { name: 'max@example.org ist meine Adresse' })).toBeInTheDocument();
  });

  it('eigene Adressen: Ergänzen und Entfernen mit altem Stand lässt stehen, was inzwischen dazukam', async () => {
    const { api } = await world();
    await api.setMyEmail('alt@example.org', true);
    api.onSettingsChanged = () => () => {}; // die Meldung kommt erst nach dem Klick
    render(<App api={api} now={() => BASE} />);
    const event = await screen.findByRole('button', { name: /Jour fixe/ });
    const saved = async () => (await api.sharedSettings()).myEmails;

    // Der Dialog kennt nur „alt“, vom anderen Gerät kam „neu“.
    fireEvent.click(event);
    const dialog = await screen.findByRole('dialog', { name: 'Jour fixe' });
    const mine = await within(dialog).findByRole('button', { name: 'max@example.org ist meine Adresse' });
    await api.setMyEmail('neu@example.org', true);
    fireEvent.click(mine);
    await waitFor(async () => expect(await saved()).toEqual(['alt@example.org', 'max@example.org', 'neu@example.org']));
    fireEvent.click(within(dialog).getByRole('button', { name: 'Abbrechen' }));

    fireEvent.keyDown(window, { key: ',', ctrlKey: true });
    const section = await screen.findByRole('region', { name: 'Kalender-Abos' });
    const remove = await within(section).findByRole('button', { name: 'max@example.org entfernen' });
    // Entfernt wurde inzwischen „neu“, dazu kam „spät“.
    await api.setMyEmail('neu@example.org', false);
    await api.setMyEmail('spät@example.org', true);
    fireEvent.click(remove);
    await waitFor(() => expect(remove).not.toBeInTheDocument());
    expect(await saved()).toEqual(['alt@example.org', 'spät@example.org']);
    fireEvent.change(within(section).getByRole('textbox', { name: 'E-Mail-Adresse' }), { target: { value: 'b@example.org, a@example.org' } });
    fireEvent.click(within(section).getByRole('button', { name: 'Hinzufügen' }));
    await waitFor(async () => expect(await saved()).toEqual(['a@example.org', 'alt@example.org', 'b@example.org', 'spät@example.org']));
  });

  it('eigene Adressen: Scheitert eine von mehreren, steht die gespeicherte da und der Text bleibt zum Wiederholen', async () => {
    const { api } = await world();
    const { setMyEmail } = api;
    api.setMyEmail = async (address, mine) => {
      if (address.startsWith('b@')) throw new Error('Datenbank gesperrt');
      return setMyEmail(address, mine);
    };
    render(<App api={api} now={() => BASE} />);
    await screen.findByRole('button', { name: /Jour fixe/ });
    fireEvent.keyDown(window, { key: ',', ctrlKey: true });
    const section = await screen.findByRole('region', { name: 'Kalender-Abos' });
    const input = await within(section).findByRole('textbox', { name: 'E-Mail-Adresse' });
    fireEvent.change(input, { target: { value: 'a@example.org b@example.org' } });
    fireEvent.click(within(section).getByRole('button', { name: 'Hinzufügen' }));
    expect(await within(section).findByText(/Einstellung nicht gespeichert: .*Datenbank gesperrt/)).toBeInTheDocument();
    expect(within(section).getByText('a@example.org')).toBeInTheDocument();
    expect(within(section).queryByText('b@example.org')).toBeNull();
    expect(input).toHaveValue('a@example.org b@example.org');
    api.setMyEmail = setMyEmail;
    fireEvent.click(within(section).getByRole('button', { name: 'Hinzufügen' }));
    expect(await within(section).findByText('b@example.org')).toBeInTheDocument();
    expect(within(section).getAllByText('a@example.org')).toHaveLength(1);
    expect(input).toHaveValue('');
    expect(within(section).queryByText(/nicht gespeichert/)).toBeNull();
  });

  it('eine Adresse vom anderen Gerät gilt sofort in Timeline und Dialog; Angekreuztes bleibt', async () => {
    const { api } = await world();
    render(<App api={api} now={() => BASE} />);
    const entry = await screen.findByRole('button', { name: /Jour fixe/ });
    await waitFor(() => expect(entry).toHaveTextContent('3 Teilnehmer'));
    fireEvent.click(entry);
    const dialog = await screen.findByRole('dialog', { name: 'Jour fixe' });
    fireEvent.click(await within(dialog).findByRole('checkbox', { name: /Ich/ }));
    fireEvent.click(within(dialog).getByRole('checkbox', { name: /Anna Berger/ }));
    await act(() => api.setMyEmail('max@example.org', true));
    await waitFor(() => expect(within(dialog).queryByRole('checkbox', { name: /Max Muster/ })).toBeNull());
    expect(within(dialog).getByRole('checkbox', { name: /Ich/ })).toBeChecked();
    expect(within(dialog).getByRole('checkbox', { name: /Anna Berger/ })).not.toBeChecked();
    await waitFor(() => expect(screen.getByRole('button', { name: /Jour fixe/ })).toHaveTextContent('2 Teilnehmer'));
    // Auch, was gerade dazukam, wird nicht erwähnt.
    fireEvent.click(within(dialog).getByRole('button', { name: 'Notiz anlegen' }));
    expect(await screen.findByDisplayValue('Jour fixe')).toBeInTheDocument();
    expect((await api.listPeople()).map((p) => p.displayName).sort()).toEqual(['Anna Berger', 'Ich']);
  });

  it('scheitert „Das bin ich“, steht der Teilnehmer wieder da', async () => {
    const { api } = await world();
    api.setMyEmail = async () => {
      throw new Error('Datenbank gesperrt');
    };
    render(<App api={api} now={() => BASE} />);
    fireEvent.click(await screen.findByRole('button', { name: /Jour fixe/ }));
    const dialog = await screen.findByRole('dialog', { name: 'Jour fixe' });
    fireEvent.click(await within(dialog).findByRole('button', { name: 'max@example.org ist meine Adresse' }));
    expect(await screen.findByText(/Einstellung nicht gespeichert: .*Datenbank gesperrt/)).toBeInTheDocument();
    expect(await within(dialog).findByRole('checkbox', { name: /Max Muster/ })).toBeInTheDocument();
  });

  it('eigene Adressen folgen dem anderen Gerät; eine halb getippte neue bleibt stehen', async () => {
    const { api } = await world();
    render(<App api={api} now={() => BASE} />);
    await screen.findByRole('button', { name: /Jour fixe/ });
    fireEvent.keyDown(window, { key: ',', ctrlKey: true });
    const section = await screen.findByRole('region', { name: 'Kalender-Abos' });
    const input = await within(section).findByRole('textbox', { name: 'E-Mail-Adresse' });
    fireEvent.change(input, { target: { value: 'halb@' } });
    await act(() => api.setMyEmail('dort@example.org', true));
    expect(await within(section).findByText('dort@example.org')).toBeInTheDocument();
    expect(input).toHaveValue('halb@');
    // Lässt es sich nicht lesen, bleibt die Liste.
    const read = vi.spyOn(api, 'sharedSettings').mockRejectedValue(new Error('Datenbank gesperrt'));
    act(() => api.emit('settings-changed'));
    await waitFor(() => expect(read).toHaveBeenCalled());
    await act(async () => {});
    expect(within(section).getByText('dort@example.org')).toBeInTheDocument();
    read.mockRestore();
    await act(() => api.setMyEmail('dort@example.org', false));
    await waitFor(() => expect(within(section).queryByText('dort@example.org')).toBeNull());
    expect(input).toHaveValue('halb@');
  });

  it('maskUrl zeigt nur Schema und Host', () => {
    expect(maskUrl('https://calendar.example.org/private-abc123/basic.ics')).toBe('https://calendar.example.org/…');
    expect(maskUrl('kaputt')).toBe('…');
  });
});
